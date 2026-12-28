//! The model itself, over the whole of the document: turned, brought
//! nearer, and pressed on. The game's renderer draws it
//! ([`ObjectPicture`]), its unsaved shape with it; until that is read, and
//! where that renderer refuses it, it is drawn plainly. It is drawn again
//! only when something it shows is not what it was. [`View::version`] is
//! one version of a part by itself, for its card.

use std::collections::BTreeMap;
use std::sync::Arc;

use bitmap_edit::density;
use dear_imgui_rs::{TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::Piece;

use super::bumps;
use super::lay::Lay;
use super::parts::{short, thousands, tidy};
use super::shape::{Eye, Shape};
use super::{Bench, Desk, Facts};
use crate::app::art_reads::is_reading;
use crate::app::map_pack::Picture;
use crate::app::model_damage::hit::Blow;
use crate::app::model_view::laid::{Met, Shown, Skinned, stretch_inks};
use crate::app::model_view::pick::{self, PartShape};
use crate::app::model_view::raster::Canvas;
use crate::app::model_view::{self, Garment, Orbit, Posed, SetupEdit, Shading, ViewState};
use crate::app::object_picture::ObjectPicture;
use crate::fields::model_view::selection::{Around, Projection, Surfaces, Under};
use crate::ui::kit::bar;
use crate::ui::kit::card::SMALL_PICTURE;
use crate::ui::kit::drag::{self, Cargo};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::marks::{Health, Over};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pad::Does;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::map_list::MapListUi;
use crate::ui::screens::parts::left_out;
use crate::ui::shell::Cx;
use crate::viewport::Gpu;
use crate::viewport::selection_outline::Style;

/// Where the pictures drawn on the CPU are kept.
const KEPT: &str = "model-screen";
const BENEATH: &str = "model-beneath";
/// While nothing is drawn.
pub(super) const NOT_YET: &str = "The model is not drawn yet";
/// How far from the picture's sides the line between two ways to see the
/// model stays: there it can be taken again.
const LINE_ENDS: [f32; 2] = [0.03, 0.97];
/// A hit takes this much of the health until a weapon is picked.
const TENTH: f32 = 0.1;
/// What a hit takes from a thing that has no health.
const LEAST: f32 = 10.0;

/// A picture on the device, or one for it.
pub(in crate::ui::screens) enum Texture {
    Gpu { id: ExternalTextureId, _texture: wgpu::Texture },
    Cpu(Arc<Picture>),
}

impl Texture {
    fn new(gpu: &mut Gpu<'_>, posed: &Posed, shading: Shading, camera: &Camera, size: [u32; 2], lit: bool, lies: Option<&Shown>, backdrop: crate::app::pose_background::Backdrop) -> Self {
        if let Some(lies) = lies {
            return Self::on_stage(gpu, lies.draw(posed, camera, size), posed, camera, backdrop);
        }
        if shading == Shading::Textured {
            let texture = model_view::textured_on(gpu.device, gpu.queue, posed, camera, size, lit, backdrop);
            let view = texture.create_view(&Default::default());
            if let Ok(id) = gpu.renderer.register_external_texture(&view) {
                return Self::Gpu { id, _texture: texture };
            }
        }
        Self::on_stage(gpu, model_view::shaded(posed, camera, size, shading == Shading::Wireframe), posed, camera, backdrop)
    }

    /// `canvas`, drawn with no ground of its own, over the grid. None where
    /// the device does not take it.
    pub(in crate::ui::screens) fn on_grid(gpu: &mut Gpu<'_>, canvas: &Canvas, camera: &Camera, bounds: model_view::framing::Bounds) -> Option<Self> {
        let texture = crate::app::pose_backdrop_gpu::over_canvas(gpu.device, gpu.queue, canvas, camera, bounds);
        let id = gpu.renderer.register_external_texture(&texture.create_view(&Default::default())).ok()?;
        Some(Self::Gpu { id, _texture: texture })
    }

    fn on_stage(gpu: &mut Gpu<'_>, canvas: Canvas, posed: &Posed, camera: &Camera, backdrop: crate::app::pose_background::Backdrop) -> Self {
        let grid = backdrop == crate::app::pose_background::Backdrop::Grid;
        let over = grid.then(|| Self::on_grid(gpu, &canvas, camera, posed.visible_bounds())).flatten();
        over.unwrap_or_else(|| Self::of(canvas))
    }

    pub(in crate::ui::screens) fn of(canvas: Canvas) -> Self {
        Self::Cpu(Arc::new(Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba }))
    }

    pub(in crate::ui::screens) fn id(&self, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, key: &str) -> Option<TextureId> {
        match self {
            Self::Gpu { id, .. } => Some(id.texture_id()),
            Self::Cpu(picture) => pictures.picture(gpu, key, picture),
        }
    }

    pub(in crate::ui::screens) fn free(self, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, key: &str) {
        match self {
            Self::Gpu { id, .. } => {
                let _ = gpu.renderer.unregister_external_texture(id);
            }
            Self::Cpu(_) => pictures.forget(gpu, key),
        }
    }
}

/// The picture as it was last drawn, with where everything in it is.
struct Drawn {
    tag: TagId,
    /// The plain picture, once it is asked for.
    texture: Option<Texture>,
    /// How its pictures lie, drawn in place of the model's own look.
    lies: Option<Shown>,
    posed: Posed,
    orbit: Orbit,
    bounds: model_view::framing::Bounds,
    camera: Camera,
    aspect: f32,
    surfaces: Surfaces,
    /// Its faces one by one, while the way its pictures lie is looked at.
    faces: Option<Skinned>,
}

impl Drawn {
    fn shapes(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) -> &[PartShape] {
        self.surfaces.regions(cx.app, tag, &self.posed)
    }

    fn things(&mut self) -> &[PartShape] {
        self.surfaces.fittings(&self.posed)
    }

    fn faces(&mut self) -> &Skinned {
        let posed = &self.posed;
        self.faces.get_or_insert_with(|| Skinned::new(&posed.piece, &posed.nodes))
    }

    /// The face at `at`, where nothing the look carries is before it.
    fn face_at(&mut self, at: [f32; 2]) -> Option<Met> {
        self.face_from(&self.camera.clone(), self.aspect, at)
    }

    /// The same, seen by another camera.
    fn face_from(&mut self, camera: &Camera, aspect: f32, at: [f32; 2]) -> Option<Met> {
        let faces = self.faces();
        let (face, material, far) = faces.at(camera, aspect, at)?;
        let met = faces.met((face, material), camera, aspect, at);
        let before = pick::at(self.things(), camera, aspect, at).is_some_and(|(_, thing)| thing < far);
        (!before).then_some(met)
    }

    /// The part at `at`, seen by another camera.
    fn part_from(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, camera: &Camera, aspect: f32, at: [f32; 2]) -> Option<String> {
        pick::at(self.shapes(cx, tag), camera, aspect, at).map(|(s, _)| s.region.clone())
    }

    /// What is at `at`, 0 to 1 from the top left.
    fn at(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, at: [f32; 2]) -> Option<Under> {
        self.surfaces.at(cx.app, tag, &self.posed, &self.camera, self.aspect, at)
    }

    fn around(&mut self, cx: &mut Cx<'_, '_>, part: &str) -> &Around {
        self.surfaces.around(cx.app, self.tag, &self.posed, &self.camera, self.aspect, part)
    }

    fn outline(&mut self, cx: &mut Cx<'_, '_>, what: &Under, style: Style, corner: [f32; 2], room: [f32; 2]) -> bool {
        let picture = Projection::new(&self.posed, &self.camera, self.aspect, corner, room);
        self.surfaces.draw(cx.ui, cx.app, self.tag, &picture, what, style)
    }
}

/// What a card's picture is of, and what it was drawn from.
#[derive(Default)]
struct Small {
    of: Option<u64>,
    /// The part, until its picture is whole.
    to_draw: Option<(Posed, Camera)>,
    whole: ObjectPicture,
    /// The game's renderer drew it.
    lit: bool,
    /// The plain picture.
    texture: Option<Texture>,
    /// The frames it was last asked for and last worked on in.
    asked: usize,
    tried: usize,
}

/// The model once more, its stretch at the left of a line and the squares at
/// its right.
struct Beneath {
    key: String,
    texture: Texture,
    camera: Camera,
    aspect: f32,
    faces: Skinned,
}

/// Where the line stands, and whether it is held.
struct Split {
    at: f32,
    held: bool,
}

impl Default for Split {
    fn default() -> Self {
        Self { at: 0.46, held: false }
    }
}

#[derive(Default)]
pub(super) struct View {
    key: String,
    drawn: Option<Result<Drawn, String>>,
    /// The same by the game's renderer, and whether that is what shows.
    whole: ObjectPicture,
    lit: bool,
    beneath: Option<Beneath>,
    split: Split,
    /// What the pointer is over.
    over: Option<Under>,
    small: BTreeMap<(String, String), Small>,
    /// The model the small pictures are of, and the frame the last was made.
    small_of: Option<TagId>,
    made: usize,
}

pub(super) fn texels(ui: &Ui, points: [f32; 2]) -> [u32; 2] {
    let scale = ui.io().display_framebuffer_scale();
    [0, 1].map(|i| (points[i] * scale[i]).round().max(1.0) as u32)
}

/// Everything the picture is made of.
fn made_of(cx: &Cx<'_, '_>, f: &Facts, state: &ViewState, size: [u32; 2]) -> String {
    let off = |marker: &str| state.show_damage && f.hurt.as_ref().is_some_and(|h| h.broken_off(marker));
    let carries: Vec<_> = f.look().filter(|_| state.fitted).map(|v| v.objects.iter().filter(|o| !off(&o.marker)).collect()).unwrap_or_default();
    format!(
        "{:?}|{}|{}|{}|{:?}|{carries:?}|{:?}|{:?}|{}|{:?}|{:?}|{}|{size:?}",
        f.tag,
        cx.app.shown_tags().rev(),
        cx.app.model_view_revision(),
        cx.app.lit(),
        f.setup.picks(),
        state.animation,
        state.overlay,
        state.transport.frame.to_bits(),
        state.shading,
        state.orbit,
        state.root_motion,
    ) + &format!("|{}|{}|{:?}|{:?}", state.shape, state.bumps, state.far, cx.app.model_view.backdrop)
}

impl View {
    /// How long what moves by itself in its materials takes to come round.
    pub(super) fn swing(&self) -> Option<f64> {
        self.whole.swing().filter(|_| self.lit)
    }

    /// What is drawn, as it was last read.
    pub(super) fn piece(&self) -> Option<Arc<Piece>> {
        self.drawn.as_ref()?.as_ref().ok().map(|d| d.posed.piece.clone())
    }

    /// The points of the model by name.
    pub(super) fn points(&self) -> impl Iterator<Item = &str> {
        let markers = match &self.drawn {
            Some(Ok(d)) => d.posed.markers.as_slice(),
            _ => &[],
        };
        markers.iter().map(|(name, _)| name.as_str())
    }

    /// The bones, each with the one it hangs from.
    pub(super) fn bones(&self) -> Vec<(String, i16)> {
        match &self.drawn {
            Some(Ok(d)) => {
                let name = |(n, name): (usize, &Option<String>)| name.clone().unwrap_or_else(|| format!("bone {n}"));
                d.posed.piece.node_names.iter().enumerate().map(name).zip(d.posed.parents.iter().copied()).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Goes to `part`, or to what is fitted to `point`, or to all of it.
    pub(super) fn frame(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, part: Option<&str>, point: Option<&str>) {
        let on = match (&mut self.drawn, part) {
            (Some(Ok(d)), Some(part)) => d.shapes(cx, f.tag).iter().find(|s| s.region == part).and_then(PartShape::bounds),
            (Some(Ok(d)), None) if point.is_some() => d.things().iter().find(|s| Some(s.region.as_str()) == point).and_then(PartShape::bounds),
            _ => None,
        };
        let orbit = &mut cx.app.model_view.state.orbit;
        orbit.go_to(on);
    }

    /// With `waits` what is drawn stays: it is about to change again.
    fn redraw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, size: [u32; 2], room: [f32; 2], waits: bool, lay: &Lay) {
        let state = cx.app.model_view.state.clone();
        let (lies_as, lies) = lay.shown(cx).unzip();
        let key = made_of(cx, f, &state, size) + lies_as.as_deref().unwrap_or_default();
        if (self.key == key || waits) && self.drawn.is_some() {
            return;
        }
        let posed = cx.app.model_view_pose(f.tag);
        let reading = posed.as_ref().is_err_and(|why| is_reading(why));
        if reading && matches!(&self.drawn, Some(Ok(was)) if was.tag == f.tag) {
            return;
        }
        self.key = if reading { String::new() } else { key };
        if let Some(Ok(Drawn { texture: Some(was), .. })) = self.drawn.take() {
            was.free(cx.gpu, &mut cx.studio.map_list, KEPT);
        }
        self.drawn = Some(posed.map(|posed| {
            let bottom = size::ROW * 1.5 / room[1].max(1.0);
            let (camera, bounds) = model_view::stage_camera(&posed, &state.orbit, f.setup.target.group.0, size, bottom);
            Drawn {
                tag: f.tag,
                texture: None,
                lies,
                orbit: state.orbit,
                bounds,
                camera,
                aspect: size[0] as f32 / size[1].max(1) as f32,
                posed,
                surfaces: Surfaces::default(),
                faces: None,
            }
        }));
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, lay: &mut Lay, shape: &mut Shape, bumps: &mut bumps::Bench, bench: Bench) {
        let ui = cx.ui;
        Area::here(ui, cx.room).draw(ui, |area| self.on_stage(cx, f, desk, lay, shape, bumps, bench, area));
    }

    fn on_stage(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, lay: &mut Lay, shape: &mut Shape, bumps: &mut bumps::Bench, bench: Bench, area: Area) {
        let ui = cx.ui;
        let room = area.size();
        let (corner, _) = area.corners();
        let shaping = bench == Bench::Shape;
        let faces = bench == Bench::Wrap;
        let size = texels(ui, room);
        self.redraw(cx, f, size, room, shaping && shape.holds(), lay);
        if faces && lay.split_model(ui) && matches!(&self.drawn, Some(Ok(_))) {
            self.over = None;
            self.dropped(cx, f, desk, corner);
            return self.on_comparison(cx, f, desk, lay, true, area);
        }
        // The Wrap bench says what is picked at the top.
        let facts = !faces && (self.over.is_some() || desk.part.is_some() || desk.point.is_some());
        let mut lacks = Vec::new();
        let Some(drawn) = &mut self.drawn else { return };
        let (picture, why) = match drawn {
            Ok(d) => {
                // What shows stays while the shape changes in every frame.
                let whole = if d.lies.is_some() {
                    None
                } else if shaping && shape.holds() {
                    self.whole.last().filter(|_| self.lit)
                } else {
                    self.whole.model(cx.app, cx.gpu, (f.setup.target.drawn(), f.setup.picks()), &d.posed, d.camera, size)
                };
                self.lit = whole.is_some();
                if d.lies.is_none() && !(shaping && shape.holds()) {
                    lacks = self.whole.left_out(self.lit).to_vec();
                }
                // The words of a part take the place of why it is plain, and an
                // edit of the shape is plain until it is read.
                let said = self.whole.said(self.lit).filter(|_| d.lies.is_none() && !facts && (!shaping || self.lit || self.whole.is_refused()));
                // While its shape is changed that goes without saying.
                let notes = d.posed.notes.iter().filter(|n| !shaping || *n != model_view::UNSAVED);
                let notes: Vec<&str> = notes.chain(&said).map(String::as_str).collect();
                let picture = whole.or_else(|| {
                    let (shading, lit) = (cx.app.model_view.state.shading, cx.app.lit());
                    let texture = d.texture.get_or_insert_with(|| Texture::new(cx.gpu, &d.posed, shading, &d.camera, size, lit, d.lies.as_ref(), cx.app.model_view.backdrop));
                    texture.id(cx.gpu, &mut cx.studio.map_list, KEPT)
                });
                (picture, notes.join(". "))
            }
            Err(why) => (None, why.clone()),
        };
        let does = match bench {
            Bench::Shape => "Click to pick, drag round what to pick. Alt and drag turns the picture, scroll goes nearer",
            Bench::Wrap => "Click to pick, double-click for the whole piece. Shift-drag adds a box of faces. Drag to turn it, scroll to go nearer",
            Bench::Damage => "Click a part to hit it, Shift and click to mend it. Drag to turn it, scroll to go nearer",
            Bench::Bumps => "Click a line to pick what it is of. Drag to turn it, scroll to go nearer",
            _ => "Click a part to pick it. Drag to turn it, scroll to go nearer",
        };
        let tip = Tip::new("The model", does);
        let stage = Stage { id: "model-picture", tip, picture, icon: Icon::Volume, words: &why, busy: false };
        let hit = stage.show_as(ui, room, &[], Some(Does { slides: true, picked: Some("Goes to what is picked") }));
        let boxing = if faces && let Ok(drawn) = &mut *drawn {
            let (camera, aspect) = (drawn.camera, drawn.aspect);
            lay.box_model(ui, &hit, area, drawn.faces(), &camera, aspect)
        } else {
            false
        };
        if !boxing && hit.moved()
            && let Ok(drawn) = drawn
        {
            // A drag is the tool's while there is one in hand.
            let turns = if shaping { shape.turns() } else { !bumps.holds() };
            let turn = if turns { hit.turn } else { hit.flown };
            let orbit = &mut cx.app.model_view.state.orbit;
            crate::fields::model_view::turn(orbit, drawn.camera, drawn.bounds, room, &hit, turn, ui);
        }
        if faces && drag::carrying() {
            let mouse = ui.io().mouse_pos();
            let uv = [0, 1].map(|i| (mouse[i] - corner[i]) / room[i].max(1.0));
            let met = self.drawn.as_mut().and_then(|d| d.as_mut().ok()).and_then(|d| d.face_at(uv));
            lay.dropped(cx, area, met);
        }
        self.dropped(cx, f, desk, corner);
        if hit.picked && (!faces || !lay.frame_selection()) {
            self.frame(cx, f, desk.part.clone().as_deref(), desk.point.clone().as_deref());
        }
        let Some(Ok(drawn)) = &mut self.drawn else { return };

        // A turn or a walk through the keys leaves what the pointer is over.
        let mouse = ui.io().mouse_pos();
        let uv = [0, 1].map(|i| (mouse[i] - corner[i]) / room[i].max(1.0));
        let looks = hit.touch.hovered && !hit.touch.held;
        let over = Over::new(corner, room);
        let show_markers = cx.app.model_view.state.markers;
        let mut markers = Vec::new();
        if !faces && !shaping && bench != Bench::Bumps && (show_markers || desk.point.is_some()) {
            markers = model_view::marker_points(&drawn.posed, &drawn.camera, drawn.aspect);
            if !show_markers {
                markers.retain(|(name, _)| desk.point.as_ref() == Some(name));
            }
        }
        let near_point = looks.then(|| over.point_at(&markers, mouse)).flatten();
        let point = |n: usize| Under::Thing(markers[n].0.clone());
        self.over = if looks && !faces {
            near_point.map(point).or_else(|| drawn.at(cx, f.tag, uv))
        } else {
            None
        };
        left_out(cx, "model-left-out", corner, room, &lacks);
        if faces {
            if looks {
                lay.over(drawn.face_at(uv));
            }
            if let Some((at, whole)) = lay.model_click(ui, &hit).filter(|_| !boxing) {
                let (camera, aspect) = (drawn.camera, drawn.aspect);
                desk.pick(drawn.part_from(cx, f.tag, &camera, aspect, at));
                lay.press(drawn.face_at(at), ui.io().key_shift(), whole, desk.part.as_deref());
            }
            if lay.near
                && let Some(near) = lay.looks_at(drawn.faces())
            {
                cx.app.model_view.state.orbit.go_to(Some(near));
            }
            let (camera, aspect) = (drawn.camera, drawn.aspect);
            lay.on_model(&over, drawn.faces(), &camera, aspect);
            if let Some((name, words)) = lay.named() {
                over.title(ui, &name, &words);
            }
            if let Some((words, once)) = lay.also().filter(|_| why.is_empty()) {
                over.said(ui, if once { Icon::Done } else { Icon::Mirror }, &words);
            }
            wrap_count(ui, &over, &drawn.posed, lay);
            return;
        }
        if shaping {
            // What is under the pointer as it is let go of is what was.
            let under = match &self.over {
                Some(Under::Part(part)) => Some(part.clone()),
                _ => None,
            };
            let picked = shape.part().map(Under::Part);
            if let Some(what) = self.over.clone().filter(|w| matches!(w, Under::Part(_)) && Some(w) != picked.as_ref()) {
                drawn.outline(cx, &what, Style::Hovered, corner, room);
            }
            if let Some(what) = picked.as_ref().filter(|_| !shape.picks()) {
                drawn.outline(cx, what, Style::Selected, corner, room);
            }
            if cx.app.model_view.state.bones {
                let (camera, aspect) = (&drawn.camera, drawn.aspect);
                over.bones(&model_view::bones(&drawn.posed, camera, aspect), &model_view::joints(&drawn.posed, camera, aspect));
            }
            let eye = Eye { camera: drawn.camera, aspect: drawn.aspect, corner, room, bounds: drawn.posed.bounds };
            let around = drawn.around(cx, &shape.part().unwrap_or_default());
            shape.draw(cx, desk, &eye, &hit.touch, &over, around, under);
            if why.is_empty() {
                if let Some((name, words)) = shape.facts() {
                    over.facts(ui, &name, &words);
                }
                count(ui, &over, &drawn.posed);
            }
            return;
        }
        if bench == Bench::Bumps {
            if cx.app.model_view.state.bones {
                let (camera, aspect) = (&drawn.camera, drawn.aspect);
                over.bones(&model_view::bones(&drawn.posed, camera, aspect), &model_view::joints(&drawn.posed, camera, aspect));
            }
            let eye = Eye { camera: drawn.camera, aspect: drawn.aspect, corner, room, bounds: drawn.posed.bounds };
            bumps.draw(cx, desk, &eye, &drawn.posed.nodes, &hit, &over);
            return;
        }
        if let Some(at) = hit.at {
            match over.point_at(&markers, mouse).map(point).or_else(|| drawn.at(cx, f.tag, at)) {
                Some(Under::Thing(point)) => desk.pick_point(point),
                Some(Under::Part(part)) => pressed(cx, f, desk, bench, Some(part)),
                None => pressed(cx, f, desk, bench, None),
            }
        }
        if hit.touch.asks_menu(ui) {
            // The menu is about the part it was opened on.
            match self.over.clone() {
                Some(Under::Part(part)) => desk.pick(Some(part)),
                Some(Under::Thing(point)) => desk.pick_point(point),
                None => {}
            }
        }
        let asked = parts_menu(cx, f, desk, &hit.touch);

        let bones = cx.app.model_view.state.bones;
        let picked = desk.part.clone().map(Under::Part).or_else(|| desk.point.clone().map(Under::Thing));
        let hovered_mesh = self.over.as_ref().filter(|w| picked.as_ref() != Some(*w))
            .is_some_and(|what| drawn.outline(cx, what, Style::Hovered, corner, room));
        let picked_mesh = picked.as_ref().is_some_and(|what| drawn.outline(cx, what, Style::Selected, corner, room));
        if bones {
            let (camera, aspect) = (&drawn.camera, drawn.aspect);
            over.bones(&model_view::bones(&drawn.posed, camera, aspect), &model_view::joints(&drawn.posed, camera, aspect));
        }
        let near_point = if show_markers {
            near_point
        } else {
            markers.retain(|(name, _)| desk.point.as_ref() == Some(name));
            if markers.is_empty() && desk.point.is_some() {
                markers = model_view::marker_points(&drawn.posed, &drawn.camera, drawn.aspect);
                markers.retain(|(name, _)| desk.point.as_ref() == Some(name));
            }
            looks.then(|| over.point_at(&markers, mouse)).flatten()
        };
        over.named_points(ui, &markers, desk.point.as_deref().filter(|_| !picked_mesh), near_point.filter(|_| !hovered_mesh && !(picked_mesh && self.over == picked)));
        let damage = bench == Bench::Damage;
        let health_tags = damage && desk.tags && f.plan.as_ref().is_some_and(|p| p.known);
        if health_tags {
            health(cx, f, desk, drawn, &over);
        }
        if damage {
            damage_hint(ui, area);
        }
        // The line at its foot is the picture's own note when it has one.
        if why.is_empty() && !health_tags {
            if let Some((name, words)) = self.over.as_ref().or(picked.as_ref()).and_then(|w| said_of(f, w)) {
                over.facts(ui, &name, &words);
            }
            count(ui, &over, &drawn.posed);
        }
        match asked {
            Some(Asked::Fit) => self.frame(cx, f, desk.part.clone().as_deref(), desk.point.clone().as_deref()),
            Some(Asked::Hide(part)) => desk.edit(cx.app, f, SetupEdit::Show { region: part, visible: false }),
            Some(Asked::All) => desk.edit(cx.app, f, SetupEdit::Reset),
            None => {}
        }
    }

    /// Stretch to the left of a draggable line, squares to the right.
    /// Both the full model view and the secondary weapon view pick faces
    /// with the camera used to draw this comparison.
    pub(super) fn comparison(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, lay: &mut Lay, primary: bool) {
        let ui = cx.ui;
        Area::here(ui, cx.room).draw(ui, |area| self.on_comparison(cx, f, desk, lay, primary, area));
    }

    fn on_comparison(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, lay: &mut Lay, primary: bool, area: Area) {
        let ui = cx.ui;
        let room = area.size();
        let (corner, _) = area.corners();
        let Some(Ok(drawn)) = &mut self.drawn else { return };
        let size = texels(ui, room);
        if let Some((lies_as, shown)) = lay.both(cx) {
            let key = format!("{}|{lies_as}|{}|{size:?}", self.key, self.split.at.to_bits());
            if self.beneath.as_ref().is_none_or(|b| b.key != key) {
                if let Some(was) = self.beneath.take() {
                    was.texture.free(cx.gpu, &mut cx.studio.map_list, BENEATH);
                }
                let camera = model_view::camera_for(&drawn.posed, &drawn.orbit, size);
                let canvas = shown.split(&drawn.posed, &camera, size, self.split.at);
                let texture = Texture::on_stage(cx.gpu, canvas, &drawn.posed, &camera, cx.app.model_view.backdrop);
                self.beneath = Some(Beneath { key, texture, camera, aspect: size[0] as f32 / size[1].max(1) as f32, faces: drawn.faces().again() });
            }
        }
        let picture = self.beneath.as_ref().and_then(|b| b.texture.id(cx.gpu, &mut cx.studio.map_list, BENEATH));
        let tip = Tip::new("Stretch and squares", "Drag the line to see more of one. Click a face to pick it. Drag beside the line to turn the model");
        let id = if primary { "model-picture" } else { BENEATH };
        let stage = Stage { id, tip, picture, icon: Icon::Picture, words: "", busy: false };
        let hit = stage.show_as(ui, room, &[], Some(Does { slides: true, picked: primary.then_some("Goes to what is picked") }));
        let Some(beneath) = &self.beneath else { return };

        let over = Over::new(corner, room);
        let mouse = ui.io().mouse_pos();
        let was_held = self.split.held;
        let on_line = hit.touch.hovered && over.on_line(self.split.at, mouse);
        self.split.held = hit.touch.held && (was_held || hit.touch.pressed && on_line);
        let boxing = primary && !self.split.held && !was_held && lay.box_model(ui, &hit, area, &beneath.faces, &beneath.camera, beneath.aspect);
        if self.split.held {
            self.split.at = over.along(mouse).clamp(LINE_ENDS[0], LINE_ENDS[1]);
        } else if hit.moved() && !was_held && !boxing {
            let orbit = &mut cx.app.model_view.state.orbit;
            crate::fields::model_view::turn(orbit, beneath.camera, drawn.bounds, room, &hit, hit.turn, ui);
        }
        let (camera, aspect) = (beneath.camera, beneath.aspect);
        let uv = [0, 1].map(|i| (mouse[i] - corner[i]) / room[i].max(1.0));
        if hit.touch.hovered && !hit.touch.held && !on_line {
            lay.over(drawn.face_from(&camera, aspect, uv));
        }
        if drag::carrying() {
            let met = drawn.face_from(&camera, aspect, uv);
            lay.dropped(cx, area, met);
        }
        if let Some((at, whole)) = lay.model_click(ui, &hit).filter(|_| !was_held && !boxing) {
            desk.pick(drawn.part_from(cx, f.tag, &camera, aspect, at));
            lay.press(drawn.face_from(&camera, aspect, at), ui.io().key_shift(), whole, desk.part.as_deref());
        }
        if primary && (hit.picked || lay.near) {
            lay.near = true;
            if let Some(near) = lay.looks_at(&beneath.faces) {
                cx.app.model_view.state.orbit.go_to(Some(near));
            }
        }
        lay.on_model(&over, &beneath.faces, &camera, aspect);
        over.divide(ui, self.split.at, ["Stretch", "Squares"], on_line || self.split.held);

        let labels = ["Coarse", "Sharp"];
        let shade = if primary { over.scale(ui, labels, &stretch_inks()) } else { over.weapon_scale(ui, labels, &stretch_inks()) };
        let shade = shade.map(|along| format!("This shade is {:.2}× the usual sharpness", density::of_shade(along)));
        match shade.or_else(|| lay.density()) {
            Some(words) => over.count(ui, &words),
            None if primary => wrap_count(ui, &over, &drawn.posed, lay),
            None => {}
        }
    }

    /// A version's card let go of over the picture: the look wears it.
    fn dropped(&self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, corner: [f32; 2]) {
        let end = [corner[0] + cx.room[0], corner[1] + cx.room[1]];
        let landed = drag::land(cx.ui, corner, end, |c| match &c.what {
            Cargo::Value { field, .. } if field.starts_with(CARD) => Some(Ok(format!("Puts {} on it", c.name))),
            _ => None,
        });
        let Some(Cargo::Value { field, text }) = landed.map(|c| c.what) else { return };
        let (Some(region), Some(index)) = (field.strip_prefix(CARD), f.setup.variant) else { return };
        let permutation = (!text.is_empty()).then_some(text);
        desk.edit(cx.app, f, SetupEdit::Dress(vec![Garment { index, region: region.to_owned(), permutation }]));
    }

    /// The picture of `region`'s version called `name`, once it is made:
    /// one a frame, all of a part from the same place.
    pub(super) fn version(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, region: &str, name: &str) -> Option<TextureId> {
        let of = f.setup.target.drawn();
        if self.small_of != Some(of) {
            self.small_of = Some(of);
            self.forget_small(cx);
        }
        let of = {
            use std::hash::{Hash, Hasher};
            let mut of = std::hash::DefaultHasher::new();
            (cx.app.shown_tags().rev(), cx.app.model_view_revision()).hash(&mut of);
            of.finish()
        };
        let key = (region.to_owned(), name.to_owned());
        let kept = format!("model-version:{region}:{name}");
        let frame = cx.ui.frame_count();
        let size = texels(cx.ui, SMALL_PICTURE.map(|v| v * 1.25));
        if let Some(small) = self.small.get_mut(&key) {
            small.asked = frame;
        }
        let mine = self.small.get(&key).map_or(Some(0), |s| (s.of != Some(of) || s.to_draw.is_some()).then_some(s.tried));
        if let Some(mine) = mine {
            crate::perf::keep_drawing("the versions of a part");
            // The one that has waited longest of those that show.
            let waits = |s: &Small| s.to_draw.is_some() && s.asked + 1 >= frame && s.tried < mine;
            if self.made != frame && !self.small.values().any(waits) {
                self.made = frame;
                let small = self.small.entry(key.clone()).or_default();
                (small.asked, small.tried) = (frame, frame);
                if small.of != Some(of) {
                    let first = f.setup.versions(region).first().map(|v| cx.app.model_part_pose(f.tag, region, v));
                    let posed = cx.app.model_part_pose(f.tag, region, name);
                    let reading = |p: &Result<Posed, String>| p.as_ref().is_err_and(|why| is_reading(why));
                    // One that is not in yet is asked for again.
                    if !reading(&posed) && !first.as_ref().is_some_and(reading) {
                        small.of = Some(of);
                        let first = first.and_then(Result::ok).map(|p| p.bounds);
                        let orbit = Orbit { on: first, ..Orbit::default() };
                        small.to_draw = posed.ok().map(|posed| {
                            let camera = model_view::camera_for(&posed, &orbit, size);
                            (posed, camera)
                        });
                        small.lit &= small.to_draw.is_some();
                        if let Some(texture) = small.texture.take() {
                            texture.free(cx.gpu, &mut cx.studio.map_list, &kept);
                        }
                    }
                }
                if let Some((posed, camera)) = &small.to_draw {
                    let drawn = small.whole.part(cx.app, cx.gpu, posed, *camera, size).is_some();
                    let refused = small.whole.is_refused();
                    // The last picture stays until there is another.
                    small.lit = drawn || small.lit && !refused;
                    if !small.lit && small.texture.is_none() {
                        small.texture = Some(Texture::new(cx.gpu, posed, Shading::Textured, camera, size, true, None, crate::app::pose_background::Backdrop::Plain));
                    }
                    if drawn || refused {
                        small.to_draw = None;
                    }
                }
            }
        }
        let small = self.small.get(&key)?;
        if small.lit {
            return small.whole.last();
        }
        small.texture.as_ref()?.id(cx.gpu, &mut cx.studio.map_list, &kept)
    }

    fn forget_small(&mut self, cx: &mut Cx<'_, '_>) {
        for ((region, name), small) in std::mem::take(&mut self.small) {
            small.whole.free(cx.gpu);
            if let Some(texture) = small.texture {
                texture.free(cx.gpu, &mut cx.studio.map_list, &format!("model-version:{region}:{name}"));
            }
        }
    }
}


fn damage_hint(ui: &Ui, picture: Area) {
    let words = "Click a part to hit it. Shift and click mends it.";
    let inset = space::edge();
    let width = ui.calc_text_size(words)[0].ceil() + size::ICON + space::WORD + 2.0 * inset;
    picture.inset(Stick::TopLeft, [width, size::CHIP], Pad::all(inset)).overlay(ui, |chip| {
        bar::plate(ui, chip.size());
        chip.pad(Pad::sides(inset, 0.0)).draw(ui, |message| {
            feedback::message(ui, feedback::Level::Info, words, message.width());
        });
    });
}

/// How much there is of it, at the foot of the picture.
fn count(ui: &Ui, over: &Over, posed: &Posed) {
    let model = &posed.piece;
    over.count(ui, &format!("{} points   {} faces", thousands(model.model.model.vertices.len()), thousands(model.triangles())));
}

fn wrap_count(ui: &Ui, over: &Over, posed: &Posed, lay: &Lay) {
    let all = thousands(posed.piece.triangles());
    let words = lay.wearing_faces().map_or_else(|| format!("{all} faces"), |wearing| {
        format!("{all} faces   {} wear this picture", thousands(wearing))
    });
    over.count(ui, &words);
}

/// The card of a version of the part after it, as it is carried.
pub(super) const CARD: &str = "model-version:";

enum Asked {
    Fit,
    Hide(String),
    All,
}

/// The right-click menu of the picture.
fn parts_menu(cx: &mut Cx<'_, '_>, f: &Facts, desk: &Desk, on: &crate::ui::kit::touch::Touch) -> Option<Asked> {
    let ui = cx.ui;
    let _list = menu::context(ui, "model-picture-menu", on)?;
    let mut asked = None;
    let none = desk.part.is_none().then_some("Pick a part first");
    let nothing = none.filter(|_| desk.point.is_none());
    if MenuRow::new("model-part-fit", "Fit it").does("Moves the picture until the part fills it").icon(Icon::Fit).key(Bound::Own("F")).off(nothing).show(ui) {
        asked = Some(Asked::Fit);
    }
    if MenuRow::new("model-part-hide", "Hide it").does("Leaves the part out of the picture. The look keeps it").key(Bound::Own("H")).off(none).show(ui) {
        asked = desk.part.clone().map(Asked::Hide);
    }
    let shown = f.setup.regions.iter().all(|r| !r.overridden).then_some("Nothing is hidden");
    if MenuRow::new("model-part-all", "Show them all").does("Puts back every part that was hidden").key(Bound::Own("Alt+H")).off(shown).show(ui) {
        asked = Some(Asked::All);
    }
    asked
}

/// A press on `part` of the picture.
fn pressed(cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, bench: Bench, part: Option<String>) {
    let (Bench::Damage, Some(plan), Some(name)) = (bench, &f.plan, &part) else {
        return desk.pick(part);
    };
    if !plan.known {
        desk.pick(part);
        return desk.said(cx.app, "Nothing hurts it yet: give it health first");
    }
    let blow = if cx.ui.io().key_shift() {
        Blow::Mend { part: name.clone() }
    } else {
        let section = plan.part(name).and_then(|p| p.section).or(plan.elsewhere);
        Blow::Hit { section, damage: desk.hits(plan) }
    };
    match cx.app.model_blow(f.tag, blow, 1).and_then(|()| cx.app.model_hurt(f.tag)) {
        Ok((_, hurt)) => {
            desk.state = hurt.state(name);
            desk.go = true;
        }
        Err(why) => desk.said(cx.app, &why),
    }
    desk.pick(part);
}

impl Desk {
    /// What one hit takes off.
    pub(super) fn hits(&self, plan: &crate::app::model_damage::plan::Plan) -> f32 {
        self.with.as_ref().map_or_else(|| if plan.health > 0.0 { plan.health * TENTH } else { LEAST }, |(_, d)| *d)
    }
}

/// How much is left of each part, over the part.
fn health(cx: &mut Cx<'_, '_>, f: &Facts, desk: &Desk, drawn: &mut Drawn, over: &Over) {
    let (Some(plan), Some(hurt)) = (&f.plan, &f.hurt) else { return };
    let (camera, aspect) = (drawn.camera, drawn.aspect);
    let shapes = drawn.shapes(cx, f.tag);
    let tags: Vec<(&str, f32, String, [f32; 2])> = plan
        .parts
        .iter()
        .filter_map(|p| {
            let section = plan.section(Some(&p.name))?;
            let (a, b) = shapes.iter().find(|s| s.region == p.name)?.place(&camera, aspect)?;
            let left = hurt.left(plan, section.index);
            Some((p.name.as_str(), left, tidy(left * plan.points(section)), [0, 1].map(|i| (a[i] + b[i]) * 0.5)))
        })
        .collect();
    let tags: Vec<Health<'_>> = tags
        .iter()
        .map(|(name, left, points, at)| Health { name, left: *left, points, at: *at, picked: desk.part.as_deref() == Some(name) })
        .collect();
    over.health(cx.ui, &tags);
}

/// `lf_wheel`, `base  31.3 of 250 health`, or `chaingun`, `at turret`.
fn said_of(f: &Facts, what: &Under) -> Option<(String, String)> {
    let part = match what {
        Under::Part(part) => part.as_str(),
        Under::Thing(point) => {
            let object = f.look()?.fitted(point)?.object.as_deref()?;
            return Some((short(object).to_owned(), format!("at {point}")));
        }
    };
    let row = f.setup.regions.iter().find(|r| r.name == part)?;
    let mut words = row.picked.clone().unwrap_or_else(|| "left off".to_owned());
    if let Some(plan) = f.plan.as_ref().filter(|p| p.health > 0.0)
        && let Some(section) = plan.section(Some(part))
    {
        let left = f.hurt.as_ref().map_or(1.0, |h| h.left(plan, section.index));
        words = format!("{words}   {} of {} health", tidy(plan.points(section) * left), tidy(plan.health));
    }
    Some((part.to_owned(), words))
}

/// What is said where there is no model to draw.
pub(super) fn unread(cx: &mut Cx<'_, '_>, why: &str) {
    if is_reading(why) {
        feedback::empty(cx.ui, "model-reading", Icon::Volume, "Reading the model", "It comes off your disc", None, cx.room);
        return;
    }
    let act = Some(("Open its fields", "Shows every field of the tag by its name"));
    if feedback::empty(cx.ui, "model-unread", Icon::Warning, "The model could not be read", why, act, cx.room) {
        super::super::tag::show(cx.app, "data");
    }
}

/// The name of what one hit is done with.
pub(super) fn with_words(desk: &Desk) -> String {
    desk.with.as_ref().map_or_else(|| "A tenth of it".to_owned(), |(t, d)| format!("{}, {}", short(t), tidy(*d)))
}
