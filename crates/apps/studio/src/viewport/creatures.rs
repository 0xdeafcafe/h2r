//! The Creature tool on the picture (docs/apps/studio/creatures.md, "On the
//! picture"): the box each flock stays in, a dot where some of it come in
//! with the way they start off, a ring where they go, and the creatures the
//! picture has no model for. A press that moves draws a new flock's area or
//! carries a dot along; one that does not picks what is there, or puts down
//! what the tool has armed. The gizmo moves the selected one
//! (`ViewportView::creature_gizmo`).
use ::content::creatures_doc::{Flock, Sink, Source};
use dear_imgui_rs::Ui;
use dear_imguizmo::{GuizmoExt, Mode, Operation};
use scenario_edit::geometry::{self, Camera, Ray, Vec3};
use scenario_edit::marker_view::game_markers::look;
use scenario_edit::volumes::Frame;

use super::bsp_area::{Outlines, draw_triangles};
use super::desk::Desk;
use super::picture_depth::Depth;
use super::selection_outline::Style;
use super::stage::Stage;
use super::tools::{Pointer, Press, drawn_volume};
use super::world_marks::{MARK_WIDTH, Marks};
use super::{
    GizmoAt, GizmoOp, GizmoSurface, Over, StageAction, ViewportView, gizmo_look, gizmo_snap, volume_gizmo_frame, volume_gizmo_operation,
};
use crate::app::CreatureAction;
use crate::app::creatures::life::{Shown, nose};
use crate::app::creatures::{Change, Pick, Put, tall};
use crate::theme;

/// How near a dot the pointer must be to pick it, pixels.
const PICK: f32 = 9.0;
/// How far a press moves, in points, before it drags or draws.
const SLOP: f32 = 4.0;
/// The radius of a place's dot, and how far its way reaches, world units.
const DOT: f32 = 0.16;
const WAY: f32 = 1.2;
/// The flight samples are smaller than the places that can be picked.
const FLIGHT_DOT: f32 = 0.045;

/// Flock `index`'s colour: the marker palette's hues in turn.
pub(crate) fn colour(index: usize) -> [f32; 4] {
    let all = look::set::ALL;
    let [r, g, b] = all[index % all.len()];
    [r, g, b, 1.0]
}

/// Every place of `flocks`, with where it is.
fn places(flocks: &[Flock]) -> impl Iterator<Item = (Pick, Vec3)> + '_ {
    flocks.iter().enumerate().flat_map(|(f, flock)| {
        let sources = flock.sources.iter().enumerate().map(move |(n, s)| (Pick::Source(f, n), s.at));
        sources.chain(flock.sinks.iter().enumerate().map(move |(n, s)| (Pick::Sink(f, n), s.at)))
    })
}

/// The one of `of` nearest `at` (pixels on a picture `size` large) within
/// [`PICK`].
fn nearest(of: impl Iterator<Item = (Pick, Vec3)>, camera: &Camera, aspect: f32, size: [f32; 2], at: [f32; 2]) -> Option<Pick> {
    of.filter_map(|(pick, p)| {
        let s = camera.project(p, aspect)?;
        let d = (s[0] * size[0] - at[0]).hypot(s[1] * size[1] - at[1]);
        (d <= PICK).then_some((pick, d))
    })
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .map(|(pick, _)| pick)
}

/// The flock a creature or an area under the pointer is of: a creature
/// first, then the nearest area.
fn flock_at(desk: &Desk<'_>, pointer: &Pointer, size: [f32; 2], at: [f32; 2]) -> Option<Pick> {
    let living = &**desk.creatures.life.shown();
    let body = living.iter().filter_map(|one| {
        let model = creature_model(desk, one)?;
        let (lo, hi) = model.bounds()?;
        let middle = geometry::scale(geometry::add(lo, hi), 0.5);
        let span = geometry::sub(hi, lo);
    let radius = geometry::dot(span, span).sqrt() * 0.5 * one.size;
        pointer.ray.sphere(creature_point(one, middle), radius)?;
        let t = creature_triangles(one, model).filter_map(|t| pointer.ray.triangle(&t)).min_by(f32::total_cmp)?;
        super::gameplay::in_front(desk.session, &pointer.ray, desk.layers, t).then_some((t, Pick::Flock(one.flock)))
    }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, pick)| pick);
    let dots = living.iter().filter(|one| creature_model(desk, one).is_none()).map(|one| (Pick::Flock(one.flock), one.at));
    body.or_else(|| nearest(dots, &pointer.camera, pointer.aspect, size, at)).or_else(|| {
        let boxes = (0..desk.session.flocks().len()).filter_map(|f| Some((f, desk.flock_frame(f)?.hit(&pointer.ray)?)));
        boxes.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(f, _)| Pick::Flock(f))
    })
}

type CreatureModel = scenario_edit::native_view::preview::Piece;

fn creature_model<'a>(desk: &'a Desk<'_>, one: &Shown) -> Option<&'a CreatureModel> {
    if !desk.creatures.drawn || !desk.layers.visible(scenario_edit::layers::LayerId::Objects) {
        return None;
    }
    desk.creatures.life.model(one.tag?).map(AsRef::as_ref)
}

fn creature_point(one: &Shown, p: Vec3) -> Vec3 {
    std::array::from_fn(|i| one.at[i] + one.size * (p[0] * one.axes[0][i] + p[1] * one.axes[1][i] + p[2] * one.axes[2][i]))
}

fn creature_triangles<'a>(one: &'a Shown, piece: &'a CreatureModel) -> impl Iterator<Item = [Vec3; 3]> + 'a {
    let model = &piece.model.model;
    model.draws.iter().flat_map(|draw| {
        let start = draw.first_index as usize;
        model.indices[start..start + draw.index_count as usize].as_chunks::<3>().0
    }).map(|tri| tri.map(|id| creature_point(one, model.vertices[id as usize].position)))
}

fn round_marker(at: Vec3, radius: f32) -> impl Iterator<Item = [Vec3; 3]> {
    let point = move |i| {
        let (s, c) = (i as f32 * std::f32::consts::TAU / 24.0).sin_cos();
        [at[0] + c * radius, at[1] + s * radius, at[2]]
    };
    (0..24).map(move |i| [at, point(i), point(i + 1)])
}

fn creature_dot(at: Vec3, radius: f32) -> impl Iterator<Item = [Vec3; 3]> {
    let point = move |axis: usize, k| {
        let mut p = at;
        p[axis] += if k >> axis & 1 == 0 { -radius } else { radius };
        p
    };
    (0..8).map(move |i| [point(0, i), point(1, i), point(2, i)])
}

/// Where the ray meets the level ground of height `z`.
fn at_height(ray: &Ray, z: f32) -> Option<Vec3> {
    let along = (z - ray.origin[2]) / ray.dir[2];
    (along.is_finite() && along > 0.0).then(|| std::array::from_fn(|k| ray.origin[k] + ray.dir[k] * along))
}

/// `pick` put at `to`.
fn moved(flocks: &[Flock], pick: Pick, to: Vec3, yaw: Option<f32>, drag: bool) -> Option<StageAction> {
    let flock = flocks.get(pick.flock())?;
    let change = match pick {
        Pick::Flock(_) => return None,
        Pick::Source(_, n) => {
            let was = *flock.sources.get(n)?;
            Change::Source(n, Source { at: to, yaw: yaw.unwrap_or(was.yaw), ..was })
        }
        Pick::Sink(_, n) => Change::Sink(n, Sink { at: to, ..*flock.sinks.get(n)? }),
    };
    Some(StageAction::Creature(CreatureAction::Change { flock: pick.flock(), change, drag }))
}

/// What the gizmo is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Handle {
    Area(usize, Frame),
    /// A place, and the way it faces when it has one.
    Place(Pick, Vec3, Option<f32>),
}

/// The handle of what is selected, while the tool is in hand.
pub(super) fn handle(desk: &Desk<'_>) -> Option<Handle> {
    let pick = desk.creature_in_hand()?;
    let flocks = desk.session.flocks();
    if let Pick::Flock(f) = pick {
        return desk.flock_frame(f).map(|frame| Handle::Area(f, frame));
    }
    let way = match pick {
        Pick::Source(f, n) => Some(flocks[f].sources[n].yaw),
        _ => None,
    };
    Some(Handle::Place(pick, pick.place(flocks)?, way))
}

impl Handle {
    /// The gizmo's view of it. None for an area with no size.
    pub(super) fn matrix(&self) -> Option<[f32; 16]> {
        match self {
            Handle::Area(_, frame) => frame.matrix(),
            Handle::Place(_, at, way) => Some(super::encounters::matrix(*at, way.unwrap_or(0.0))),
        }
    }

    /// What of `op` it takes: an area all of it, a place no size.
    pub(super) fn op(&self, op: GizmoOp) -> GizmoOp {
        match (self, op) {
            (Handle::Area(..), op) => op,
            (Handle::Place(_, _, Some(_)), GizmoOp::Rotate) => GizmoOp::Rotate,
            (Handle::Place(..), _) => GizmoOp::Translate,
        }
    }

    /// The command that puts it where the gizmo has it.
    pub(super) fn dragged(&self, flocks: &[Flock], op: GizmoOp, model: &[f32; 16]) -> Option<StageAction> {
        match self {
            Handle::Area(flock, frame) => {
                let frame = volume_gizmo_frame(op, frame, model)?;
                Some(StageAction::Creature(CreatureAction::Area { flock: *flock, frame, drag: true }))
            }
            Handle::Place(pick, at, way) => {
                let (to, yaw) = super::encounters::moved(op, *at, way.unwrap_or(0.0), model);
                moved(flocks, *pick, to, way.map(|_| yaw), true)
            }
        }
    }
}

/// What a press that is still down is on.
#[derive(Clone, Copy, Debug)]
enum On {
    /// A place, and where it stood.
    Place(Pick, Vec3),
    /// The level: what is armed, where it was pressed and the area drawn.
    Level { put: Put, at: Vec3, area: Option<Frame> },
    /// A flock, picked when it was pressed.
    Flock,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    on: On,
    /// Where on the picture it was pressed, in points.
    from: [f32; 2],
    moved: bool,
}

/// What the tool keeps between frames.
#[derive(Default)]
pub(crate) struct CreatureInput {
    press: Option<Held>,
    /// The gizmo has the drag under way.
    pub(super) handles: bool,
    outlines: Outlines,
}

impl CreatureInput {
    pub(crate) fn put_away(&mut self) {
        self.press = None;
    }

    pub(super) fn under_way(&self) -> bool {
        self.press.is_some_and(|p| p.moved)
    }

    /// The area being drawn.
    fn drawn(&self) -> Option<Frame> {
        match self.press?.on {
            On::Level { area, .. } => area,
            _ => None,
        }
    }

    pub(super) fn outline(&mut self, ui: &Ui, desk: &Desk<'_>, over: &Over<'_>, free: bool, depth: &Depth) {
        if !desk.creatures.on {
            return;
        }
        let mouse = ui.io().mouse_pos();
        let pixel = [mouse[0] - over.origin[0], mouse[1] - over.origin[1]];
        let uv: [f32; 2] = std::array::from_fn(|i| pixel[i] / over.size[i].max(1.0));
        let flocks = desk.session.flocks();
        let selected = desk.creature_selected();
        let hovered = if free && uv.iter().all(|u| (0.0..=1.0).contains(u)) {
            let pointer = Pointer::at(*over.camera, uv, over.size[0] / over.size[1].max(1.0));
            nearest(places(flocks), over.camera, pointer.aspect, over.size, pixel).or_else(|| {
                matches!(desk.creatures.placing, None | Some(Put::Flock)).then(|| flock_at(desk, &pointer, over.size, pixel)).flatten()
            }).filter(|pick| Some(*pick) != selected)
        } else {
            None
        };
        for (outline, pick, style) in [(&mut self.outlines.hovered, hovered, Style::Hovered), (&mut self.outlines.selected, selected, Style::Selected)] {
            let Some(pick) = pick else { continue };
            let Some(flock) = flocks.get(pick.flock()) else { continue };
            let kind = match pick {
                Pick::Source(_, n) => (0, n, 0),
                Pick::Sink(_, n) => (1, n, 0),
                Pick::Flock(f) => (2, f, desk.creatures.life.serial()),
            };
            let key = (desk.session.world_rev(), desk.session.placement_rev(), pick.flock(), kind, desk.creatures.life.model_rev(),
                desk.creatures.drawn, desk.layers.visible(scenario_edit::layers::LayerId::Objects));
            let triangles = || {
                let mut triangles = Vec::new();
                match pick {
                    Pick::Source(_, n) => {
                        if let Some(source) = flock.sources.get(n) {
                            triangles.extend(round_marker(source.at, source.radius.max(DOT * 1.6)));
                        }
                    }
                    Pick::Sink(_, n) => {
                        if let Some(sink) = flock.sinks.get(n) {
                            let radius = if sink.radius > 0.0 { sink.radius } else { 1.0 };
                            triangles.extend(round_marker(sink.at, radius));
                        }
                    }
                    Pick::Flock(f) => {
                        for one in desk.creatures.life.shown().iter().filter(|one| one.flock == f) {
                            if let Some(model) = creature_model(desk, one) {
                                triangles.extend(creature_triangles(one, model));
                            } else if !desk.creatures.drawn || one.tag.is_none() {
                                let glyph = geometry::glyph_scale(over.camera.eye(), one.at);
                                triangles.extend(creature_dot(one.at, glyph * DOT * 0.5 * one.size.max(0.5)));
                            }
                        }
                    }
                }
                triangles
            };
            draw_triangles(outline, ui, over.camera, over.rect(), key, style, Some(depth), triangles);
        }
    }

    pub(super) fn world(&self, desk: &Desk<'_>, marks: &mut Marks) {
        if !desk.creatures.on {
            return;
        }
        if let Some(corners) = self.drawn().and_then(|f| f.corners()) {
            marks.wire_box(corners, theme::WARN, MARK_WIDTH);
        }
        let picked = desk.creature_selected();
        let flocks = desk.session.flocks();
        for (f, flock) in flocks.iter().enumerate() {
            let mine = picked.is_some_and(|p| p.flock() == f);
            let mut hue = colour(f);
            hue[3] = if mine { 0.95 } else { 0.55 };
            if let Some(corners) = desk.flock_frame(f).and_then(|a| a.corners()) {
                marks.wire_box(corners, hue, MARK_WIDTH);
            }
            for s in &flock.sources {
                marks.dot(s.at, DOT, colour(f));
                marks.ring(s.at, s.radius.max(DOT * 1.6), hue, 1.5);
                let tip = geometry::add(s.at, [s.yaw.cos() * WAY, s.yaw.sin() * WAY, 0.0]);
                marks.line(s.at, tip, hue, MARK_WIDTH);
            }
            for s in &flock.sinks {
                // 0 counts as 1.
                let radius = if s.radius > 0.0 { s.radius } else { 1.0 };
                marks.ring(s.at, radius, hue, 1.5);
                marks.cross(s.at, DOT * 1.5, colour(f), MARK_WIDTH);
            }
            if mine && !(desk.creatures.show_flight && desk.creatures.life.flies(f)) {
                for from in &flock.sources {
                    for to in &flock.sinks {
                        marks.line(from.at, to.at, theme::DIM, 1.0);
                    }
                }
            }
        }
        if let Some(flock) = picked.filter(|_| desk.creatures.show_flight).map(Pick::flock) {
            for at in desk.creatures.life.flight(flock) {
                marks.dot(at, FLIGHT_DOT, theme::TEXT);
            }
        }
        for one in desk.creatures.life.shown().iter().filter(|one| !desk.creatures.drawn || one.tag.is_none()) {
            let ink = colour(one.flock);
            marks.dot(one.at, DOT * 0.5 * one.size.max(0.5), ink);
            marks.line(one.at, nose(one), ink, 1.5);
        }
    }
}

/// Each flock's name over its area.
pub(super) fn overlay(ui: &Ui, desk: &Desk<'_>, cam: &Camera, rect: [f32; 4]) {
    if !desk.creatures.on {
        return;
    }
    let aspect = rect[2] / rect[3].max(1.0);
    let picked = desk.creature_selected().map(Pick::flock);
    use crate::ui::kit::{marks::Over, tokens::{self as t, size, space}};
    let [x, y, w, h] = rect;
    let picture = Over::new([x, y], [w, h]);
    let cursor = ui.cursor_screen_pos();
    let pixel = |p| {
        let [u, v] = cam.project(p, aspect)?;
        ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some([x + u * w, y + v * h])
    };
    for (f, flock) in desk.session.flocks().iter().enumerate() {
        let top = desk.flock_frame(f).and_then(|a| Some((a.center()?, a.size[2])));
        let at = top.map(|(c, tall)| [c[0], c[1], c[2] + tall * 0.5]).or_else(|| flock.sources.first().map(|s| s.at));
        if let Some([px, py]) = at.and_then(pixel) {
            let name = if flock.name.is_empty() { format!("Flock {}", f + 1) } else { flock.name.clone() };
            let name = crate::ui::kit::overlay::fit_text(ui, &name, w * 0.4);
            let ink = if picked == Some(f) { t::TEXT } else { t::DIM };
            picture.chip(ui, [px - ui.calc_text_size(&name)[0] * 0.5, py - size::TOOL - space::WORD], &name, ink);
        }
        if picked != Some(f) {
            continue;
        }
        let entries = flock.sources.iter().enumerate().map(|(i, s)| (s.at, Pick::Source(f, i), "Entry", i));
        let exits = flock.sinks.iter().enumerate().map(|(i, s)| (s.at, Pick::Sink(f, i), "Exit", i));
        for (at, pick, kind, i) in entries.chain(exits) {
            if let Some([px, py]) = pixel(at) {
                let ink = if desk.creature_selected() == Some(pick) { t::LINK } else { t::TEXT };
                picture.chip(ui, [px + space::WORD, py + space::ICON], &format!("{kind} {}", i + 1), ink);
            }
        }
    }
    ui.set_cursor_screen_pos(cursor);
}

impl ViewportView {
    /// The gizmo on what is selected with the Creature tool
    /// (docs/apps/studio/creatures.md): it moves, turns and sizes a flock's
    /// area, moves a place, and turns where they come from. A whole drag is
    /// one undo step.
    pub(super) fn creature_gizmo(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        let handle = handle(&stage.desk())?;
        let mut model = handle.matrix()?;
        let start = model;
        let gizmo = ui.guizmo();
        gizmo.set_drawlist_window();
        gizmo.set_rect(origin[0], origin[1], size[0], size[1]);
        gizmo.set_orthographic(false);
        let slot = GizmoSurface::Viewport.index();
        gizmo_look::begin(&gizmo, size, self.handle[slot]);
        let kind = handle.op(self.op);
        let op = match (&handle, kind) {
            (Handle::Place(..), GizmoOp::Rotate) => Operation::ROTATE_Z,
            _ => volume_gizmo_operation(kind),
        };
        let mode = if self.local || kind == GizmoOp::Scale { Mode::Local } else { Mode::World };
        let snap = self.snap_now(ui);
        let mut config = gizmo.manipulate_config(view, proj, &mut model).operation(op).mode(mode);
        if let Some(snap) = gizmo_snap(kind, &snap) {
            config = config.snap(snap);
        }
        let changed = config.build();
        let r = (gizmo.is_over(), gizmo.is_using());
        let at = GizmoAt {
            surface: GizmoSurface::Viewport,
            camera: *stage.desk().session.camera(),
            origin,
            size,
            aspect: size[0] / size[1].max(1.0),
        };
        self.decorate(ui, &gizmo, &at, &start, &model, op, &snap);
        if !r.1 {
            self.drag[slot] = None;
        }
        if changed {
            let action = handle.dragged(stage.desk().session.flocks(), kind, &model);
            if let Some(action) = action {
                stage.dispatch(action);
                self.tools.creature.handles = true;
            }
        }
        // Its own drag only: the pane and the pointer drag too.
        if !r.1 && std::mem::take(&mut self.tools.creature.handles) {
            stage.dispatch(StageAction::Creature(CreatureAction::EndGesture));
        }
        Some(r)
    }

    /// Its frame, while it is in hand. `free` is a pointer on the picture
    /// and off every handle. Answers whether it took the pointer.
    pub(super) fn creature_input(&mut self, stage: &mut dyn Stage, pointer: &Pointer, press: Press, free: bool, size: [f32; 2]) -> bool {
        if self.tool_armed() || !stage.desk().creatures.on {
            self.tools.creature.put_away();
            return false;
        }
        if press.cancel && let Some(held) = self.tools.creature.press.take() {
            if let (On::Place(pick, was), true) = (held.on, held.moved) {
                carry(stage, pick, was);
                stage.dispatch(StageAction::Creature(CreatureAction::EndGesture));
            }
            return true;
        }
        let pixel: [f32; 2] = std::array::from_fn(|i| pointer.uv[i] * size[i]);
        let inside = free && pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
        if press.pressed && inside {
            // The second press of a double click would put it there twice.
            if press.double {
                return true;
            }
            let Some(on) = self.creature_under(stage, pointer, pixel, size) else { return false };
            self.tools.creature.press = Some(Held { on, from: pixel, moved: false });
        }
        let Some(mut held) = self.tools.creature.press.take() else { return false };
        held.moved |= (pixel[0] - held.from[0]).hypot(pixel[1] - held.from[1]) > SLOP;
        if held.moved {
            match &mut held.on {
                On::Place(pick, was) => {
                    // What flies keeps its height; what walks, the ground.
                    let flies = stage.desk().creatures.life.flies(pick.flock());
                    let to = if flies { at_height(&pointer.ray, was[2]) } else { self.level_hit(stage, pointer).map(|h| h.point) };
                    if let Some(to) = to {
                        carry(stage, *pick, to);
                    }
                }
                On::Level { put: Put::Flock | Put::Area, at, area } => {
                    // Off the level it stays as it was last.
                    if let Some(to) = self.level_hit(stage, pointer) {
                        *area = drawn_volume(*at, to.point);
                    }
                }
                _ => {}
            }
        }
        if !press.released {
            self.tools.creature.press = Some(held);
            crate::perf::keep_drawing("creature drag");
            return true;
        }
        match held.on {
            On::Place(..) if held.moved => stage.dispatch(StageAction::Creature(CreatureAction::EndGesture)),
            On::Level { put, at, area } => put_down(stage, pointer, size, pixel, (put, at, area)),
            _ => {}
        }
        true
    }

    /// What a press is on, picked at once unless it may be the start of a
    /// drawn area. None: the press is the picture's.
    fn creature_under(&self, stage: &mut dyn Stage, pointer: &Pointer, pixel: [f32; 2], size: [f32; 2]) -> Option<On> {
        let desk = stage.desk();
        let flocks = desk.session.flocks();
        let place = nearest(places(flocks), &pointer.camera, pointer.aspect, size, pixel);
        if let Some((pick, at)) = place.and_then(|p| Some((p, p.place(flocks)?))) {
            stage.dispatch(StageAction::Creature(CreatureAction::Select(Some(pick))));
            return Some(On::Place(pick, at));
        }
        let Some(put) = desk.creatures.placing else {
            let pick = flock_at(&desk, pointer, size, pixel)?;
            stage.dispatch(StageAction::Creature(CreatureAction::Select(Some(pick))));
            return Some(On::Flock);
        };
        if put != Put::Flock && desk.creature_selected().is_none() {
            stage.desk_mut().info("Pick a flock first");
            return Some(On::Flock);
        }
        match self.level_hit(stage, pointer) {
            Some(hit) => Some(On::Level { put, at: hit.point, area: None }),
            // A flock can be over the sky.
            None => {
                let pick = flock_at(&stage.desk(), pointer, size, pixel);
                match pick {
                    Some(pick) => stage.dispatch(StageAction::Creature(CreatureAction::Select(Some(pick)))),
                    None => stage.desk_mut().info("Press on the level: a flock is put over its ground"),
                }
                Some(On::Flock)
            }
        }
    }
}

/// A place carried to `to`, as one step until it is let go.
fn carry(stage: &mut dyn Stage, pick: Pick, to: Vec3) {
    let action = moved(stage.desk().session.flocks(), pick, to, None, true);
    if let Some(action) = action {
        stage.dispatch(action);
    }
}

/// A press on the level was let go: with an area drawn, or as a click.
fn put_down(stage: &mut dyn Stage, pointer: &Pointer, size: [f32; 2], pixel: [f32; 2], (put, at, area): (Put, Vec3, Option<Frame>)) {
    let desk = stage.desk();
    let picked = desk.creature_selected().map(Pick::flock);
    let action = match (put, picked) {
        (Put::Flock, _) => match flock_at(&desk, pointer, size, pixel).filter(|_| area.is_none()) {
            // A click on a flock picks it: a new one there is drawn.
            Some(pick) => Some(CreatureAction::Select(Some(pick))),
            None => area.or_else(|| drawn_volume(at, at)).map(|area| CreatureAction::Add { name: None, area }),
        },
        (Put::Area, Some(flock)) => area.or_else(|| drawn_volume(at, at)).map(|mut frame| {
            let was = desk.flock_frame(flock).map_or_else(|| tall(desk.creatures.life.flies(flock)), |f| f.size[2]);
            frame.size[2] = frame.size[2].max(was);
            CreatureAction::Area { flock, frame, drag: false }
        }),
        (Put::Source, Some(flock)) => {
            let at = lifted(&desk, flock, at);
            let like = desk.session.flocks()[flock].sources.last().copied();
            let source = like.map_or(Source { at, radius: 1.0, ..Source::default() }, |s| Source { at, ..s });
            Some(CreatureAction::AddSource { flock, source })
        }
        (Put::Sink, Some(flock)) => Some(CreatureAction::AddSink { flock, sink: Sink { at: lifted(&desk, flock, at), radius: 1.0 } }),
        (_, None) => None,
    };
    if let Some(action) = action {
        stage.dispatch(StageAction::Creature(action));
    }
}

/// `at` on the ground, up in the middle of the air of a flock that flies.
fn lifted(desk: &Desk<'_>, flock: usize, at: Vec3) -> Vec3 {
    if !desk.creatures.life.flies(flock) {
        return at;
    }
    let up = desk.flock_frame(flock).map_or(2.0, |f| f.size[2] * 0.5);
    geometry::add(at, [0.0, 0.0, up])
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use scenario_edit::fixture;
    use scenario_edit::geometry::Tri;

    use super::*;
    use crate::app::shell_tests::Temp;
    use crate::app::world_tool::WorldTool;
    use crate::app::{Action, App};

    const SIZE: [f32; 2] = [1600.0, 900.0];

    /// An invented level with one creature over a floor, the tool in hand.
    fn level(t: &Temp) -> (App, ViewportView) {
        let map = t.0.join("arena.map");
        std::fs::write(&map, fixture::fixture_with_spare(*b"crea")).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.edits_to_target();
        app.session.build_scenes = false;
        app.dispatch(Action::OpenSource(map));
        app.dispatch(Action::SetAllowGrowth(true));
        app.sync_tags();
        let c = |x: f32, y: f32| [x, y, 0.0];
        let n = [0.0, 0.0, 1.0];
        app.session.set_world_for_tests(vec![
            Tri { p: [c(-1e3, -1e3), c(1e3, -1e3), c(1e3, 1e3)], n },
            Tri { p: [c(-1e3, -1e3), c(1e3, 1e3), c(-1e3, 1e3)], n },
        ]);
        app.take_world_tool(WorldTool::Creature).unwrap();
        (app, ViewportView::new())
    }

    /// The pointer over `at`, as a camera from the side has it on the
    /// picture and with a ray from straight above.
    fn over(at: Vec3) -> Pointer {
        let camera = Camera { target: [12.0, 2.0, 0.0], distance: 60.0, ..Camera::default() };
        let aspect = SIZE[0] / SIZE[1];
        let uv = camera.project(at, aspect).expect("in the picture");
        let ray = Ray { origin: geometry::add(at, [0.0, 0.0, 50.0]), dir: [0.0, 0.0, -1.0] };
        Pointer { camera, ray, uv, aspect }
    }

    fn step(app: &mut App, view: &mut ViewportView, at: Vec3, press: Press) -> bool {
        view.creature_input(app, &over(at), press, true, SIZE)
    }

    fn drag(app: &mut App, view: &mut ViewportView, from: Vec3, to: Vec3) {
        assert!(step(app, view, from, Press { pressed: true, ..Press::default() }));
        step(app, view, to, Press::default());
        step(app, view, to, Press { released: true, ..Press::default() });
    }

    #[test]
    fn a_drag_on_the_ground_draws_a_flock_and_its_area() {
        let t = Temp::new("creature-tool-draw");
        let (mut app, mut view) = level(&t);
        let volumes = |app: &App| app.session.volumes().map_or(0, |v| v.triggers.len());
        let before = volumes(&app);
        drag(&mut app, &mut view, [10.0, 0.0, 0.0], [22.0, 9.0, 0.0]);
        assert_eq!((app.session.flocks().len(), volumes(&app)), (1, before + 1));
        assert_eq!(app.creatures.selected, Some(Pick::Flock(0)));
        let frame = app.desk().flock_frame(0).unwrap();
        assert!((frame.size[0] - 12.0).abs() < 1e-3 && (frame.size[1] - 9.0).abs() < 1e-3, "{frame:?}");
        app.dispatch(Action::Undo);
        assert_eq!((app.session.flocks().len(), volumes(&app)), (0, before), "one step");
    }

    #[test]
    fn a_click_on_a_flock_picks_it_and_one_beside_it_puts_another() {
        let t = Temp::new("creature-tool-click");
        let (mut app, mut view) = level(&t);
        step(&mut app, &mut view, [0.0, 0.0, 0.0], Press::click(false));
        app.creature_apply(CreatureAction::Select(None)).unwrap();
        step(&mut app, &mut view, [2.0, 2.0, 0.0], Press::click(false));
        assert_eq!((app.session.flocks().len(), app.creatures.selected), (1, Some(Pick::Flock(0))));
        step(&mut app, &mut view, [20.0, 2.0, 0.0], Press::click(false));
        assert_eq!((app.session.flocks().len(), app.creatures.selected), (2, Some(Pick::Flock(1))));
        // With nothing armed a press on nothing is the picture's.
        app.creature_apply(CreatureAction::Arm(None)).unwrap();
        assert!(!step(&mut app, &mut view, [30.0, 14.0, 0.0], Press::click(false)));
        assert!(step(&mut app, &mut view, [2.0, 2.0, 0.0], Press::click(false)));
        assert_eq!(app.creatures.selected, Some(Pick::Flock(0)));
    }

    #[test]
    fn an_end_is_put_down_carried_as_one_step_and_put_back_by_escape() {
        let t = Temp::new("creature-tool-end");
        let (mut app, mut view) = level(&t);
        step(&mut app, &mut view, [0.0, 0.0, 0.0], Press::click(false));
        app.creature_apply(CreatureAction::Arm(Some(Put::Sink))).unwrap();
        step(&mut app, &mut view, [12.0, 2.0, 0.0], Press::click(false));
        let end = Pick::Sink(0, 0);
        assert_eq!(app.creatures.selected, Some(end));
        let at = |app: &App| end.place(app.session.flocks()).unwrap();
        let was = at(&app);
        let near = |a: Vec3, b: Vec3| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-2);
        drag(&mut app, &mut view, was, [18.0, 4.0, was[2]]);
        assert!(near(at(&app), [18.0, 4.0, was[2]]), "{:?}", at(&app));
        assert!(!app.creatures.in_gesture());
        app.dispatch(Action::Undo);
        assert!(near(at(&app), was), "one step");
        step(&mut app, &mut view, was, Press { pressed: true, ..Press::default() });
        step(&mut app, &mut view, [18.0, 4.0, was[2]], Press::default());
        assert!(view.tools.creature.under_way());
        step(&mut app, &mut view, [18.0, 4.0, was[2]], Press { cancel: true, ..Press::default() });
        assert!(near(at(&app), was));
    }

    #[test]
    fn show_flight_follows_the_preview_through_pause_restart_and_edits() {
        use std::time::{Duration, Instant};

        use ::content::creatures_doc::{Manner, N};

        let t = Temp::new("creature-flight");
        let (mut app, view) = level(&t);
        let mut flock = Flock {
            name: "gulls".into(),
            creature: "crea:test_gull".into(),
            count: [1, 2],
            sources: vec![Source { at: [0.0, 0.0, 4.0], ..Source::default() }],
            ..Flock::default()
        };
        flock.go_about(Manner::from_id("birds").unwrap());
        let index = app.session.add_flock(flock, None).unwrap();
        app.creature_apply(CreatureAction::Select(Some(Pick::Flock(index)))).unwrap();
        let start = Instant::now();
        let go = |app: &mut App, ms| app.creatures_go(start + Duration::from_millis(ms));
        let trail = |app: &App| app.creatures.life.flight(index).collect::<Vec<_>>();
        let glyphs = |app: &App| {
            let mut marks = Marks::default();
            view.tools.creature.world(&app.desk(), &mut marks);
            marks.batches().glyphs.len()
        };

        app.creatures.restart();
        go(&mut app, 0);
        let initial = app.creatures.life.shown().clone();
        for ms in [100, 200, 300] {
            go(&mut app, ms);
        }
        let path = trail(&app);
        assert!(path.len() > 1);
        let without = glyphs(&app);
        app.creatures.show_flight = true;
        assert!(glyphs(&app) > without);

        app.creature_apply(CreatureAction::Moving(false)).unwrap();
        let held = app.creatures.life.shown().clone();
        go(&mut app, 10_000);
        assert_eq!(app.creatures.life.shown(), &held);
        assert_eq!(trail(&app), path);

        app.creatures.restart();
        assert!(trail(&app).is_empty());
        go(&mut app, 20_000);
        assert_eq!(app.creatures.life.shown(), &initial);
        assert!(!app.creatures.moving);
        assert_eq!(glyphs(&app), without);

        app.creature_apply(CreatureAction::Moving(true)).unwrap();
        go(&mut app, 30_000);
        assert_eq!(app.creatures.life.shown(), &initial);
        for ms in [30_100, 30_200, 30_300] {
            go(&mut app, ms);
        }
        assert_eq!(trail(&app), path);
        assert_eq!(app.creatures.life.shown(), &held);

        let wander = app.session.flocks()[index].numbers[N::Wander];
        app.creature_apply(CreatureAction::Change { flock: index, change: Change::Number(N::Wander, wander + 1.0), drag: false }).unwrap();
        go(&mut app, 30_300);
        assert!(trail(&app).is_empty());
        assert_eq!(glyphs(&app), without);
    }

    #[test]
    fn a_place_takes_no_size_and_only_where_they_come_from_turns() {
        let end = Handle::Place(Pick::Sink(0, 0), [1.0, 2.0, 3.0], None);
        assert_eq!(end.op(GizmoOp::Rotate), GizmoOp::Translate);
        let from = Handle::Place(Pick::Source(0, 0), [1.0, 2.0, 3.0], Some(0.5));
        assert_eq!([GizmoOp::Rotate, GizmoOp::Scale].map(|op| from.op(op)), [GizmoOp::Rotate, GizmoOp::Translate]);
        let flocks = [Flock { sources: vec![Source { at: [1.0, 2.0, 3.0], yaw: 0.5, radius: 2.0, ..Source::default() }], ..Flock::default() }];
        let turned = super::super::encounters::matrix([1.0, 2.0, 3.0], 1.0);
        let Some(StageAction::Creature(CreatureAction::Change { change: Change::Source(0, s), drag: true, .. })) = from.dragged(&flocks, GizmoOp::Rotate, &turned)
        else {
            panic!("a turn is a change of where they come from")
        };
        assert!((s.yaw - 1.0).abs() < 1e-4);
        assert_eq!((s.at, s.radius), ([1.0, 2.0, 3.0], 2.0));
    }

    #[test]
    fn the_ray_meets_a_height_ahead_of_it_only() {
        let down = Ray { origin: [0.0, 0.0, 10.0], dir: [0.6, 0.0, -0.8] };
        assert!(at_height(&down, 2.0).is_some_and(|p| (p[0] - 6.0).abs() < 1e-4 && (p[2] - 2.0).abs() < 1e-4));
        assert_eq!(at_height(&down, 20.0), None);
        assert_eq!(at_height(&Ray { dir: [1.0, 0.0, 0.0], ..down }, 2.0), None);
    }
}
