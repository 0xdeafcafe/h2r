//! A model's picture as the Tag screen's Preview pane shows it
//! (docs/apps/studio/design/tags.md, "Beside the form"), and the row that
//! gives `hlmt`, `mode`, `bipd`, `vehi` and `weap` tags their Model tab.
//! The Model screen (`ui::screens::model`) draws the tab. What is shown is
//! the app's (`app::model_view`), shared with `model.setup.*`, `anim.play`
//! and `anim.port`; this keeps only the uploaded picture.

use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use scenario_edit::geometry::Camera;

use crate::App;
use crate::app::art_reads::is_reading;
use crate::app::map_pack::Picture;
use crate::app::model_view::{self, Posed, Shading};
use crate::ui::kit::stage::StageHit;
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
    /// The model at rest.
    bounds: ([f32; 3], [f32; 3]),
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
            drawn.forget(gpu, pictures, "model-view");
        }
    }
}

impl Drawn {
    /// Free the picture, uploaded as `name`.
    fn forget(self, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, name: &str) {
        match self.texture {
            Texture::Gpu { id, .. } => {
                let _ = gpu.renderer.unregister_external_texture(id);
            }
            Texture::Cpu(_) => pictures.forget(gpu, name),
        }
    }
}

/// Pictures of a model from cameras of the caller's own, each by a name.
/// The model's own view keeps its orbit and its picture.
#[derive(Default)]
pub(crate) struct Shots {
    posed: Option<(String, Result<Arc<Posed>, String>)>,
    shown: HashMap<&'static str, (String, Drawn)>,
}

impl Shots {
    /// `tag`'s model as its own view has it, read again only when that
    /// changes.
    pub(crate) fn posed(&mut self, app: &mut App, tag: TagId) -> Result<Arc<Posed>, String> {
        app.model_view.state_for(tag);
        let key = pose_key(app, tag);
        if self.posed.as_ref().map(|(k, _)| k) != Some(&key) {
            // The model may be read only now, which its revision is of.
            let posed = app.model_view_pose(tag).map(Arc::new);
            self.posed = Some((pose_key(app, tag), posed));
        }
        self.posed.as_ref().map_or_else(|| Err("There is no picture of it".to_owned()), |(_, posed)| posed.clone())
    }

    /// The picture `name` of `posed` through `camera`, `view` points wide
    /// and high.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn shot(
        &mut self, ui: &Ui, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, name: &'static str, posed: &Arc<Posed>, camera: &Camera, view: [f32; 2], lit: bool,
    ) -> Option<TextureId> {
        let size = pixels(ui, view);
        let key = format!("{:p}|{lit}|{size:?}|{camera:?}", Arc::as_ptr(posed));
        if self.shown.get(name).map(|(k, _)| k) != Some(&key) {
            if let Some((_, was)) = self.shown.remove(name) {
                was.forget(gpu, pictures, name);
            }
            self.shown.insert(name, (key, render(gpu, posed, Shading::Textured, camera, size, lit)));
        }
        self.shown.get(name).and_then(|(_, drawn)| uploaded(drawn, gpu, pictures, name))
    }

    /// Free every picture.
    pub(crate) fn forget(&mut self, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        for (name, (_, drawn)) in self.shown.drain() {
            drawn.forget(gpu, pictures, name);
        }
        self.posed = None;
    }
}

/// What the pose of `tag`'s model, and what it wears, is made of.
fn pose_key(app: &App, tag: TagId) -> String {
    let state = &app.model_view.state;
    format!(
        "{tag:?}|{}|{}|{:?}|{:?}|{:?}|{:?}|{}|{}|{}",
        app.shown_tags().rev(),
        app.model_view_revision(),
        state.variant,
        state.overrides,
        state.animation,
        state.overlay,
        state.transport.frame.to_bits(),
        state.root_motion,
        state.fitted,
    )
}

/// How many pixels `view` points are.
fn pixels(ui: &Ui, view: [f32; 2]) -> [u32; 2] {
    let scale = ui.io().display_framebuffer_scale();
    [0, 1].map(|i| (view[i] * scale[i]).round().max(1.0) as u32)
}

/// The model posed for a well `view` points wide and high, drawn again only
/// when anything it shows changes.
fn redraw(ui: &Ui, app: &mut App, tag: TagId, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut ModelUi, view: [f32; 2]) {
    let size = pixels(ui, view);
    let state = app.model_view.state.clone();
    let lit = app.lit();
    let key = format!("{}|{lit}|{:?}|{:?}|{size:?}", pose_key(app, tag), state.shading, state.orbit);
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
        let drawn = posed.map(|posed| {
            let camera = model_view::camera_for(&posed, &state.orbit, size);
            render(gpu, &posed, state.shading, &camera, size, lit)
        });
        st.shown = Some((key, drawn));
    }
}

/// The picture of `drawn`, uploaded as `name`.
fn uploaded(drawn: &Drawn, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, name: &str) -> Option<TextureId> {
    match &drawn.texture {
        Texture::Gpu { id, .. } => Some(id.texture_id()),
        Texture::Cpu(pic) => pictures.picture(gpu, name, pic),
    }
}

/// The model as the Tag screen's Preview pane shows it ([`look`]).
pub(crate) struct Look {
    pub(crate) picture: TextureId,
    pub(crate) triangles: usize,
    pub(crate) bounds: ([f32; 3], [f32; 3]),
}

/// The picture of `tag`'s model in the pose and the variant picked for it,
/// `view` points wide and high, or why there is none.
pub(crate) fn look(
    ui: &Ui, app: &mut App, tag: TagId, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut ModelUi, view: [f32; 2],
) -> Result<Look, String> {
    redraw(ui, app, tag, gpu, pictures, st, view);
    match &st.shown {
        Some((_, Ok(drawn))) => {
            let picture = uploaded(drawn, gpu, pictures, "model-view").ok_or("The picture did not upload")?;
            Ok(Look { picture, triangles: drawn.triangles, bounds: drawn.bounds })
        }
        Some((_, Err(why))) => Err(why.clone()),
        None => Err("There is no picture of it".to_owned()),
    }
}

/// Look at the model, `bounds` big in a picture `view` points wide and high,
/// from where the stage says.
pub(crate) fn turn(app: &mut App, bounds: ([f32; 3], [f32; 3]), view: [f32; 2], hit: &StageHit) {
    let orbit = &mut app.model_view.state.orbit;
    orbit.slide(bounds, view, hit.slid);
    orbit.turn(hit.turn, hit.nearer);
}

/// The posed model drawn for the well: Textured on the GPU, Shaded and
/// Wireframe on the CPU (`model_view::raster`).
fn render(gpu: &mut Gpu<'_>, posed: &Posed, shading: Shading, camera: &Camera, size: [u32; 2], lit: bool) -> Drawn {
    let texture = match shading {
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
    };
    Drawn { texture, triangles: posed.piece.triangles(), bounds: posed.bounds }
}

fn cpu(canvas: model_view::raster::Canvas) -> Texture {
    Texture::Cpu(Arc::new(Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba }))
}
