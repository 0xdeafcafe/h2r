//! A model's picture as the Tag screen's Preview pane shows it
//! (docs/apps/studio/design/tags.md, "Beside the form"), and the row that
//! gives `hlmt`, `mode`, `bipd`, `vehi` and `weap` tags their Model tab.
//! The Model screen (`ui::screens::model`) draws the tab. What is shown is
//! the app's (`app::model_view`), shared with `model.setup.*`, `anim.play`
//! and `anim.port`; this keeps only the pictures of it: the game's own
//! ([`ObjectPicture`]), and a plain one where that has none.

pub(crate) mod selection;

use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use scenario_edit::geometry::Camera;

use self::selection::{Projection, Surfaces, Under};

use crate::App;
use crate::app::art_reads::is_reading;
use crate::app::map_pack::Picture;
use crate::app::model_view::{self, Posed, Setup, Shading};
use crate::app::object_picture::ObjectPicture;
use crate::ui::kit::marks::Over;
use crate::ui::kit::stage::StageHit;
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;
use crate::viewport::selection_outline::Style;

/// The tab's id (`tag.view`'s `tab`).
pub const ID: &str = "model";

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
    bounds: model_view::framing::Bounds,
    /// The plain picture, once it is asked for.
    texture: Option<Texture>,
    surfaces: Surfaces,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Pick {
    Mesh(Under),
    Seat(String),
}

/// The picture last drawn, and what it was drawn of.
#[derive(Default)]
pub struct ModelUi {
    shown: Option<(String, Result<Drawn, String>)>,
    of: Option<TagId>,
    /// Another each time [`ModelUi::shown`] is.
    serial: u64,
    /// The same by the game's renderer.
    whole: ObjectPicture,
    picked: Option<Pick>,
    seats: Option<((TagId, u64), Vec<(String, String)>)>,
}

impl ModelUi {
    /// How long what moves by itself in the picture takes to come round.
    pub(crate) fn swing(&self) -> Option<f64> {
        self.whole.swing()
    }

    /// The model as it stands in the picture, where it is seen from, how big
    /// the picture is, and a number that is another when any of them is.
    pub(crate) fn stands(&self) -> Option<(&Posed, Camera, [u32; 2], u64)> {
        let (_, Ok(drawn)) = self.shown.as_ref()? else { return None };
        Some((&drawn.posed, drawn.camera, drawn.size, self.serial))
    }

    pub(crate) fn pick_mesh(&mut self, mesh: Under) {
        self.picked = Some(Pick::Mesh(mesh));
    }

    /// Pick the closest posed part, fitting or visible seat marker in the well.
    pub(crate) fn selection(&mut self, ui: &Ui, app: &mut App, tag: TagId, group: [u8; 4], hit: &StageHit) {
        let Some((_, Ok(drawn))) = &mut self.shown else { return };
        if hit.picked {
            self.picked = None;
        }
        let room = std::array::from_fn(|i| hit.touch.max[i] - hit.touch.min[i]);
        let aspect = drawn.size[0] as f32 / drawn.size[1].max(1) as f32;
        let picture = Projection::new(&drawn.posed, &drawn.camera, aspect, hit.touch.min, room);
        let over = Over::new(hit.touch.min, room);
        let mut markers = Vec::new();
        if group == *b"vehi" {
            let doc = app.shown_tags();
            let key = (tag, doc.rev());
            if self.seats.as_ref().is_none_or(|(was, _)| *was != key) {
                let vehicle = crate::app::tag_api::read_tag(doc, tag).unwrap_or_default();
                let seats = vehicle["fields"]["seats"].as_array().into_iter().flatten().filter_map(|seat| {
                    let label = seat["label"].as_str().filter(|s| !s.is_empty())?;
                    let marker = seat["seat_marker_name"].as_str().filter(|s| !s.is_empty())?;
                    Some((label.to_owned(), marker.to_owned()))
                });
                self.seats = Some((key, seats.collect()));
            }
            if let Some((_, seats)) = &self.seats {
                for (name, at) in &drawn.posed.markers {
                    let Some((uv, _)) = model_view::project(&drawn.camera, aspect, at.position) else { continue };
                    markers.extend(seats.iter().filter(|(_, marker)| marker == name).map(|(label, _)| (label.clone(), uv)));
                }
            }
        }
        let mouse = ui.io().mouse_pos();
        let at = hit.at.or_else(|| (hit.touch.hovered && !hit.touch.held).then(|| {
            std::array::from_fn(|i| (mouse[i] - hit.touch.min[i]) / room[i].max(1.0))
        }));
        let near_point = at.and_then(|_| over.point_at(&markers, mouse));
        let hovered = near_point.map(|n| Pick::Seat(markers[n].0.clone())).or_else(|| {
            drawn.surfaces.at(app, tag, &drawn.posed, &drawn.camera, aspect, at?).map(Pick::Mesh)
        });
        if hit.at.is_some() {
            self.picked.clone_from(&hovered);
        }
        if let Some(Pick::Mesh(which)) = hovered.as_ref().filter(|which| self.picked.as_ref() != Some(*which)) {
            drawn.surfaces.draw(ui, app, tag, &picture, which, Style::Hovered);
        }
        if let Some(Pick::Mesh(which)) = &self.picked {
            drawn.surfaces.draw(ui, app, tag, &picture, which, Style::Selected);
        }
        let seat = match self.picked.as_ref() {
            Some(Pick::Seat(label)) => Some(label.as_str()),
            _ => None,
        };
        over.named_points(ui, &markers, seat, near_point);
    }

    fn forget(&mut self, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        if let Some((_, Ok(Drawn { texture: Some(texture), .. }))) = self.shown.take() {
            texture.forget(gpu, pictures, "model-view");
        }
    }
}

impl Texture {
    /// The picture, uploaded as `name`.
    fn uploaded(&self, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, name: &str) -> Option<TextureId> {
        match self {
            Texture::Gpu { id, .. } => Some(id.texture_id()),
            Texture::Cpu(pic) => pictures.picture(gpu, name, pic),
        }
    }

    /// Free it, uploaded as `name`.
    fn forget(self, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, name: &str) {
        match self {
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
    shown: HashMap<&'static str, (String, Texture)>,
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
            #[cfg(not(feature = "native"))]
            if posed.as_ref().is_err_and(|why| is_reading(why)) {
                crate::perf::keep_drawing("the model is reading");
                return posed;
            }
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
            self.shown.insert(name, (key, render(gpu, posed, Shading::Textured, camera, size, lit, Default::default())));
        }
        self.shown.get(name).and_then(|(_, drawn)| drawn.uploaded(gpu, pictures, name))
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
fn redraw(ui: &Ui, app: &mut App, tag: TagId, group: [u8; 4], gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut ModelUi, view: [f32; 2]) {
    let size = pixels(ui, view);
    let state = app.model_view.state.clone();
    let lit = app.lit();
    let backdrop = app.model_view.backdrop;
    let key = format!("{}|{lit}|{:?}|{:?}|{backdrop:?}|{size:?}", pose_key(app, tag), state.shading, state.orbit);
    if st.shown.as_ref().map(|(k, _)| k) != Some(&key) {
        let posed = app.model_view_pose(tag);
        let reading = posed.as_ref().is_err_and(|why| is_reading(why));
        // The one before stays until its bytes are here.
        if reading && st.of == Some(tag) && matches!(st.shown, Some((_, Ok(_)))) {
            return;
        }
        st.forget(gpu, pictures);
        if st.of != Some(tag) {
            st.picked = None;
        }
        st.of = Some(tag);
        let key = if reading { String::new() } else { key };
        let drawn = posed.map(|posed| {
            let bottom = crate::ui::kit::tokens::size::ROW * 1.5 / view[1].max(1.0);
            let (camera, bounds) = model_view::stage_camera(&posed, &state.orbit, group, size, bottom);
            Drawn { posed, camera, size, bounds, texture: None, surfaces: Surfaces::default() }
        });
        st.shown = Some((key, drawn));
        st.serial += 1;
    }
}

/// The plain picture of `drawn`, uploaded.
fn plain(drawn: &mut Drawn, shading: Shading, lit: bool, backdrop: crate::app::pose_background::Backdrop, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) -> Option<TextureId> {
    let Drawn { posed, camera, size, texture, .. } = drawn;
    texture.get_or_insert_with(|| render(gpu, posed, shading, camera, *size, lit, backdrop)).uploaded(gpu, pictures, "model-view")
}

/// The model as the Tag screen's Preview pane shows it ([`look`]).
pub(crate) struct Look {
    pub(crate) picture: TextureId,
    pub(crate) triangles: usize,
    pub(crate) camera: Camera,
    pub(crate) bounds: model_view::framing::Bounds,
    /// Why it is not as in the game, or what of it is not.
    pub(crate) said: Option<String>,
}

/// The picture of `tag`'s model in the pose picked for it and as `setup`
/// has it, `view` points wide and high, or why there is none.
#[allow(clippy::too_many_arguments)]
pub(crate) fn look(
    ui: &Ui, app: &mut App, (tag, setup): (TagId, &Setup), gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut ModelUi, view: [f32; 2],
) -> Result<Look, String> {
    redraw(ui, app, tag, setup.target.group.0, gpu, pictures, st, view);
    match &mut st.shown {
        Some((_, Ok(drawn))) => {
            let whole = st.whole.model(app, gpu, (setup.target.drawn(), setup.picks()), &drawn.posed, drawn.camera, drawn.size);
            let said = st.whole.said(whole.is_some()).or_else(|| {
                drawn.posed.notes.iter().find(|note| note.as_str() == model_view::framing::SWORD_BLADE_MISSING).cloned()
            });
            let picture = whole.or_else(|| plain(drawn, app.model_view.state.shading, app.lit(), app.model_view.backdrop, gpu, pictures));
            let picture = picture.ok_or("The picture did not upload")?;
            Ok(Look { picture, triangles: drawn.posed.piece.triangles(), camera: drawn.camera, bounds: drawn.bounds, said })
        }
        Some((_, Err(why))) => Err(why.clone()),
        None => Err("There is no picture of it".to_owned()),
    }
}

/// Look at the model `camera` sees in a picture `view` points wide and high,
/// from where the stage says.
pub(crate) fn turn(orbit: &mut model_view::Orbit, camera: Camera, bounds: model_view::framing::Bounds, view: [f32; 2], hit: &StageHit, turn: [f32; 2], ui: &Ui) {
    if turn == [0.0; 2] && hit.slid == [0.0; 2] && hit.nearer == 1.0 {
        return;
    }
    let pointer = if hit.touch.hovered && ui.io().mouse_wheel() != 0.0 {
        let p = ui.io().mouse_pos();
        [0, 1].map(|i| ((p[i] - hit.touch.min[i]) / view[i].max(1.0)).clamp(0.0, 1.0))
    } else {
        [0.5; 2]
    };
    let aspect = view[0].max(1.0) / view[1].max(1.0);
    let pan = hit.slid.map(|v| v / view[1].max(1.0));
    let camera = model_view::framing::navigate(camera, orbit.on.unwrap_or(bounds), aspect, turn, pan, hit.nearer, pointer);
    (orbit.yaw, orbit.pitch, orbit.held) = (camera.yaw, camera.pitch, Some(camera));
}

/// The posed model drawn for the well: Textured on the GPU, Shaded and
/// Wireframe on the CPU (`model_view::raster`).
fn render(gpu: &mut Gpu<'_>, posed: &Posed, shading: Shading, camera: &Camera, size: [u32; 2], lit: bool, backdrop: crate::app::pose_background::Backdrop) -> Texture {
    match shading {
        Shading::Textured => {
            let texture = model_view::textured_on(gpu.device, gpu.queue, posed, camera, size, lit, backdrop);
            let view = texture.create_view(&Default::default());
            match gpu.renderer.register_external_texture(&view) {
                Ok(id) => Texture::Gpu { id, _texture: texture },
                // One that does not upload is drawn shaded.
                Err(_) => cpu(model_view::shaded(posed, camera, size, false)),
            }
        }
        Shading::Shaded | Shading::Wireframe => {
            let canvas = model_view::shaded(posed, camera, size, shading == Shading::Wireframe);
            if backdrop == crate::app::pose_background::Backdrop::Grid {
                let bounds = posed.visible_bounds();
                let texture = crate::app::pose_backdrop_gpu::over_canvas(gpu.device, gpu.queue, &canvas, camera, bounds);
                if let Ok(id) = gpu.renderer.register_external_texture(&texture.create_view(&Default::default())) {
                    return Texture::Gpu { id, _texture: texture };
                }
            }
            cpu(canvas)
        }
    }
}

fn cpu(canvas: model_view::raster::Canvas) -> Texture {
    Texture::Cpu(Arc::new(Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba }))
}
