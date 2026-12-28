//! The Squad tool on the picture (docs/apps/studio/encounters.md,
//! "On the picture"): numbered starts for the selected squad, a line
//! the way each start faces, and the selected order's primary and
//! secondary area links. Each firing position has a dot in its area's
//! colour and each area has a hull round its positions.
//! A press picks a spawn or a position and a drag moves it over the level;
//! a press on neither puts there what the Squad tool has armed. The gizmo
//! moves and turns the selected one (`ViewportView::encounter_gizmo`).
use std::hash::{DefaultHasher, Hash, Hasher};

use dear_imgui_rs::Ui;
use dear_imguizmo::{GuizmoExt, Mode, Operation};
use scenario_edit::encounters::{self as enc, AreaSet, EncounterState, Target};
use scenario_edit::geometry::{self, Camera, Vec3};
use scenario_edit::marker_view::game_markers::look;

use super::desk::Desk;
use super::stage::Stage;
use super::picture_depth::Depth;
use super::selection_outline::{Outline, Style};
use super::world_marks::dot_triangles;
use super::{GizmoAt, GizmoOp, GizmoSurface, Pointer, Press, StageAction, ViewportView, gizmo_look, gizmo_snap};
use crate::app::encounters::{EncounterAction, Placing, yaw_from};
use crate::theme;
use crate::ui::kit::marks::Over;
use crate::ui::kit::tokens::{self as t, size, space};

/// How far a spawn's facing line reaches, world units.
pub const FACING: f32 = 0.8;
/// How near a spawn or position the pointer must be to pick it, pixels.
pub const PICK: f32 = 9.0;

/// The character glyph's colour (docs/apps/studio/design-standards.md,
/// "Type glyphs").
pub fn spawn_colour() -> [f32; 4] {
    let [r, g, b] = look::set::VERMILION;
    [r, g, b, 1.0]
}

/// Area `area` of zone `zone`'s colour: the marker palette's hues in
/// turn, the next zone starting further along.
pub fn area_colour(zone: usize, area: usize) -> [f32; 4] {
    let all = look::set::ALL;
    let [r, g, b] = all[(zone * 3 + area) % all.len()];
    [r, g, b, 1.0]
}

/// A column-major model matrix at `position` turned `yaw` about +Z: the
/// gizmo's view of a spawn or a firing position.
pub fn matrix(position: Vec3, yaw: f32) -> [f32; 16] {
    gizmo_look::matrix(position, [yaw, 0.0, 0.0])
}

/// What a gizmo drag sets: a turn only the facing (a spawn's), anything
/// else only the position.
pub fn moved(op: GizmoOp, position: Vec3, yaw: f32, model: &[f32; 16]) -> (Vec3, f32) {
    let (at, ypr) = geometry::decompose(model);
    match op {
        GizmoOp::Rotate => (position, ypr[0]),
        GizmoOp::Translate | GizmoOp::Scale => (at, yaw),
    }
}

/// The convex hull of `points` across the level's plane, anticlockwise,
/// each corner keeping its height. Fewer than three distinct points give
/// what there is.
pub fn hull(points: &[Vec3]) -> Vec<Vec3> {
    let mut p: Vec<Vec3> = points.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup_by(|a, b| a[0] == b[0] && a[1] == b[1]);
    if p.len() < 3 {
        return p;
    }
    let cross = |o: Vec3, a: Vec3, b: Vec3| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut lower: Vec<Vec3> = Vec::new();
    for &q in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], q) <= 0.0 {
            lower.pop();
        }
        lower.push(q);
    }
    let mut upper: Vec<Vec3> = Vec::new();
    for &q in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], q) <= 0.0 {
            upper.pop();
        }
        upper.push(q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// The squad the selection belongs to.
pub fn squad_of(target: Option<Target>) -> Option<usize> {
    match target? {
        Target::Squad(s) | Target::Start(s, _) => Some(s),
        _ => None,
    }
}

/// The area the selection belongs to.
pub fn area_of(state: &EncounterState, target: Option<Target>) -> Option<(usize, usize)> {
    match target? {
        Target::Area(z, a) => Some((z, a)),
        Target::Position(z, p) => {
            let a = enc::position_area(state.now.zones.get(z)?.positions.get(p)?);
            usize::try_from(a).ok().map(|a| (z, a))
        }
        _ => None,
    }
}

struct OrderLine {
    from: Vec3,
    to: Vec3,
    area: String,
    set: AreaSet,
}

impl OrderLine {
    fn ink(&self) -> [f32; 4] {
        match self.set {
            AreaSet::Primary => t::LINK,
            AreaSet::Secondary => t::GOLD,
        }
    }

    fn label(&self) -> String {
        let role = match self.set {
            AreaSet::Primary => "Hold",
            AreaSet::Secondary => "Fall back",
        };
        format!("{role} · {}", self.area)
    }
}

/// From the selected start, or the squad's centre, to each area's mean.
fn order_lines(state: &EncounterState, selected: Option<Target>) -> Vec<OrderLine> {
    let e = &state.now;
    let Some(s) = squad_of(selected).and_then(|s| e.squads.get(s)) else { return Vec::new() };
    let from = match selected {
        Some(Target::Start(_, i)) => s.starts.get(i).map(|raw| enc::start_position(raw)),
        _ => s.centre(),
    };
    let (Some(from), Ok(order)) = (from, usize::try_from(s.order())) else {
        return Vec::new();
    };
    let Some(order) = e.orders.get(order) else { return Vec::new() };
    [AreaSet::Primary, AreaSet::Secondary]
        .into_iter()
        .flat_map(|set| order.set(set).iter().map(move |r| (set, r)))
        .filter_map(|(set, r)| {
            let zone = e.zones.get(usize::try_from(r.zone).ok()?)?;
            let area = usize::try_from(r.area).ok()?;
            let to = zone.area_mean(area)?;
            let mut area = zone.area_name(area)?;
            if area.is_empty() {
                area = "Unnamed area".into();
            }
            Some(OrderLine { from, to, area, set })
        })
        .collect()
}

/// Keep the dash pattern in world space while limiting the geometry sent
/// to the game for long lines.
fn order_dashes(from: Vec3, to: Vec3) -> impl Iterator<Item = (Vec3, Vec3)> {
    let step = geometry::sub(to, from);
    let length = geometry::dot(step, step).sqrt();
    let count = if length.is_finite() { ((length / 0.7).ceil() as usize).min(64) } else { 0 };
    let along = move |n: f32| geometry::add(from, geometry::scale(step, n / count as f32));
    (0..count).map(move |n| (along(n as f32), along(n as f32 + 0.55)))
}

/// The selected start's facing stroke is displaced sideways in the
/// picture so a move arrow aligned with its yaw stays legible.
fn facing_tick(from: [f32; 2], to: [f32; 2], size: [f32; 2]) -> Option<[[f32; 2]; 2]> {
    let size = size.map(|n| n.max(1.0));
    let delta = [0, 1].map(|i| (to[i] - from[i]) * size[i]);
    let length = delta[0].hypot(delta[1]);
    if !length.is_finite() || length < 1.0 {
        return None;
    }
    let along = delta.map(|d| d / length);
    let [x, y] = along;
    let side = [-y, x];
    Some([12.0, 36.0].map(|d| {
        [0, 1].map(|i| from[i] + (side[i] * 10.0 + along[i] * d) / size[i])
    }))
}

fn visible(desk: &Desk<'_>, zone: &enc::Zone, at: Vec3) -> bool {
    let Some(bsp) = desk.session.current_bsp() else { return true };
    let fixed = enc::audit::zone_bsp(&zone.raw);
    desk.session.collision().and_then(|c| c.locate(at, fixed)).map(|l| l.bsp)
        .or(fixed).is_none_or(|i| i == bsp)
}

/// One area the picture has.
struct Shown {
    zone: usize,
    area: usize,
    ink: [f32; 4],
    /// Its firing points are drawn and can be pressed, not only its edge.
    points: bool,
}

/// The areas the picture has for what is picked. A squad has those its order
/// names, as they are linked: a campaign level's hundred others would bury
/// them. With nothing picked every area is there.
fn shown_areas(state: &EncounterState, selected: Option<Target>) -> Vec<Shown> {
    let e = &state.now;
    let zone_of = |z: usize, points: &dyn Fn(usize) -> bool| -> Vec<Shown> {
        let areas = e.zones.get(z).map_or(0, |zone| zone.areas.len());
        (0..areas).map(|area| Shown { zone: z, area, ink: area_colour(z, area), points: points(area) }).collect()
    };
    let ordered = |order: i16| -> Vec<Shown> {
        let mut all: Vec<Shown> = Vec::new();
        let Some(order) = usize::try_from(order).ok().and_then(|o| e.orders.get(o)) else { return all };
        for (set, ink) in [(AreaSet::Primary, t::LINK), (AreaSet::Secondary, t::GOLD)] {
            for r in order.set(set) {
                let (Ok(zone), Ok(area)) = (usize::try_from(r.zone), usize::try_from(r.area)) else { continue };
                if !all.iter().any(|had| (had.zone, had.area) == (zone, area)) {
                    all.push(Shown { zone, area, ink, points: true });
                }
            }
        }
        all
    };
    match selected {
        None => (0..e.zones.len()).flat_map(|z| zone_of(z, &|_| true)).collect(),
        Some(Target::Squad(s) | Target::Start(s, _)) => {
            let Some(squad) = e.squads.get(s) else { return Vec::new() };
            let sent = ordered(squad.order());
            match usize::try_from(squad.zone()) {
                Ok(z) if sent.is_empty() => zone_of(z, &|_| true),
                _ => sent,
            }
        }
        Some(Target::Zone(z)) => zone_of(z, &|_| true),
        Some(Target::Area(z, _) | Target::Position(z, _)) => {
            let on = area_of(state, selected).map(|(_, a)| a);
            zone_of(z, &|a| on == Some(a))
        }
        Some(Target::Order(o)) => ordered(i16::try_from(o).unwrap_or(-1)),
        Some(target @ Target::Group(_)) => match e.get(target, "initial_orders") {
            Ok(enc::Val::Int(order)) => ordered(order as i16),
            _ => Vec::new(),
        },
    }
}

/// Whether firing point `p` of zone `z` is one of those `shown`. One that is
/// in no area shows with its zone.
fn shows_point(state: &EncounterState, shown: &[Shown], selected: Option<Target>, z: usize, p: usize) -> bool {
    if selected == Some(Target::Position(z, p)) {
        return true;
    }
    let Some(raw) = state.now.zones.get(z).and_then(|zone| zone.positions.get(p)) else { return false };
    match usize::try_from(enc::position_area(raw)) {
        Ok(area) => shown.iter().any(|s| s.points && (s.zone, s.area) == (z, area)),
        Err(_) => matches!(selected, None | Some(Target::Zone(_))) && shown.iter().any(|s| s.zone == z),
    }
}

/// Whether the finding about `target` is ringed: it is about something the
/// picture has, and of the squad that is picked where one is.
fn shows_finding(state: &EncounterState, shown: &[Shown], selected: Option<Target>, target: Option<Target>) -> bool {
    match (target, squad_of(selected)) {
        (Some(Target::Position(z, p)), _) => shows_point(state, shown, selected, z, p),
        (Some(Target::Squad(s) | Target::Start(s, _)), Some(picked)) => s == picked,
        _ => selected.is_none() || target == selected,
    }
}

/// The area whose edge goes round `at` (pixels on a picture `size` large).
fn area_under(desk: &Desk<'_>, state: &EncounterState, camera: &Camera, aspect: f32, size: [f32; 2], at: [f32; 2]) -> Option<Target> {
    shown_areas(state, desk.encounter_selected()).into_iter().find_map(|s| {
        let ring: Vec<[f32; 2]> = corners(desk, state, &s)
            .into_iter()
            .filter_map(|p| camera.project(p, aspect))
            .map(|uv| [uv[0] * size[0], uv[1] * size[1]])
            .collect();
        (ring.len() >= 3 && inside(&ring, at)).then_some(Target::Area(s.zone, s.area))
    })
}

/// The corners of an area's edge, of its points in the current structure.
fn corners(desk: &Desk<'_>, state: &EncounterState, of: &Shown) -> Vec<Vec3> {
    let Some(zone) = state.now.zones.get(of.zone) else { return Vec::new() };
    let points: Vec<Vec3> = zone
        .area_positions(of.area)
        .into_iter()
        .map(|p| enc::position_at(&zone.positions[p]))
        .filter(|&p| visible(desk, zone, p))
        .collect();
    hull(&points)
}

/// `at` is inside the closed line round `ring`.
fn inside(ring: &[[f32; 2]], at: [f32; 2]) -> bool {
    let mut within = false;
    let mut last = ring[ring.len() - 1];
    for &p in ring {
        if (p[1] > at[1]) != (last[1] > at[1]) && at[0] < (last[0] - p[0]) * (at[1] - p[1]) / (last[1] - p[1]) + p[0] {
            within = !within;
        }
        last = p;
    }
    within
}

/// Where a picked squad's start has its number: over its place, in pixels.
fn number_at([x, y]: [f32; 2]) -> [f32; 2] {
    [x, y - size::TOOL]
}

/// What a press at `at` (pixels on a picture `size` large) picks: a start by
/// its place or its number, or a firing point the picture has.
fn under(desk: &Desk<'_>, state: &EncounterState, camera: &Camera, aspect: f32, size: [f32; 2], at: [f32; 2]) -> Option<Target> {
    let selected = desk.encounter_selected();
    let shown = shown_areas(state, selected);
    let there = pickable(state).filter(|(t, at)| match *t {
        Target::Position(z, p) => shows_point(state, &shown, selected, z, p) && visible(desk, &state.now.zones[z], *at),
        _ => true,
    });
    nearest(there, camera, aspect, size, at).or_else(|| {
        let s = squad_of(selected)?;
        let numbers = state.now.squads.get(s)?.starts.iter().enumerate();
        numbers
            .filter_map(|(i, raw)| {
                let uv = camera.project(enc::start_position(raw), aspect)?;
                let [x, y] = number_at([uv[0] * size[0], uv[1] * size[1]]);
                let d = (x - at[0]).hypot(y - at[1]);
                (d <= PICK).then_some((Target::Start(s, i), d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(target, _)| target)
    })
}

/// Every spawn and firing position with where it is.
fn pickable(state: &EncounterState) -> impl Iterator<Item = (Target, Vec3)> + '_ {
    let e = &state.now;
    let starts = e.squads.iter().enumerate().flat_map(|(s, q)| {
        q.starts.iter().enumerate().map(move |(i, r)| (Target::Start(s, i), enc::start_position(r)))
    });
    let positions = e.zones.iter().enumerate().flat_map(|(z, zone)| {
        zone.positions.iter().enumerate().map(move |(p, r)| (Target::Position(z, p), enc::position_at(r)))
    });
    starts.chain(positions)
}

/// The spawn or position nearest `at` (pixels on a picture `size` large)
/// within [`PICK`], spawns winning a tie.
fn nearest(
    of: impl Iterator<Item = (Target, Vec3)>,
    camera: &Camera,
    aspect: f32,
    size: [f32; 2],
    at: [f32; 2],
) -> Option<Target> {
    of.filter_map(|(t, p)| {
        let s = camera.project(p, aspect)?;
        let d = (s[0] * size[0] - at[0]).hypot(s[1] * size[1] - at[1]);
        (d <= PICK).then_some((t, d))
    })
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .map(|(t, _)| t)
}

/// The squad with the member nearest `at`, as [`nearest`] has it.
pub fn pick_squad(state: &EncounterState, camera: &Camera, aspect: f32, size: [f32; 2], at: [f32; 2]) -> Option<usize> {
    let members = pickable(state).filter(|(t, _)| matches!(t, Target::Start(..)));
    squad_of(nearest(members, camera, aspect, size, at))
}

/// Every member as a dot, for a tool that takes a squad and nothing else of
/// the encounters.
pub(super) fn members(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    let Some(state) = desk.session.encounters().filter(|s| s.error.is_none() && !desk.encounters_open()) else { return };
    for (_, at) in pickable(state).filter(|(t, _)| matches!(t, Target::Start(..))) {
        marks.dot(at, SPAWN_DOT, spawn_colour());
    }
}

/// How far a press moves, in points, before it drags what it picked.
const SLOP: f32 = 4.0;

/// A spawn or a position under a press that is still down.
#[derive(Clone, Copy)]
struct Held {
    target: Target,
    /// Where on the picture it was pressed, in points.
    from: [f32; 2],
    /// Where it stood.
    was: Vec3,
    moved: bool,
}

/// What the Squad tool keeps between frames.
#[derive(Default)]
pub(crate) struct SquadInput {
    press: Option<Held>,
    selected_ink: Outline,
    hover_ink: Outline,
    /// The gizmo has the drag under way.
    pub(super) handles: bool,
}

impl SquadInput {
    pub(super) fn outline(&mut self, ui: &Ui, desk: &Desk<'_>, camera: &Camera, rect: [f32; 4], hover: bool, depth: &Depth) {
        let Some(state) = desk.session.encounters().filter(|s| s.error.is_none() && desk.encounters_open()) else {
            return;
        };
        let [x, y, w, h] = rect;
        let aspect = w / h.max(1.0);
        let size = [w, h];
        let mouse = ui.io().mouse_pos();
        let pointer = hover.then(|| under(desk, state, camera, aspect, size, [mouse[0] - x, mouse[1] - y])).flatten();
        let selected = desk.encounter_selected();
        let start = |s: usize, i: usize| Some((enc::start_position(state.now.squads.get(s)?.starts.get(i)?), SPAWN_DOT));
        let points = |target| -> Vec<(Vec3, f32)> {
            match target {
                Some(Target::Squad(s)) => state.now.squads.get(s).into_iter().flat_map(|q| &q.starts)
                    .map(|raw| (enc::start_position(raw), SPAWN_DOT)).collect(),
                Some(Target::Start(s, i)) => start(s, i).into_iter().collect(),
                Some(Target::Position(z, p)) => state.now.zones.get(z).and_then(|zone| {
                    let at = enc::position_at(zone.positions.get(p)?);
                    visible(desk, zone, at).then_some((at, POSITION_DOT))
                }).into_iter().collect(),
                _ => Vec::new(),
            }
        };
        let matrix = camera.view_proj(aspect);
        let eye = camera.eye();
        let hovered = pointer.filter(|&t| Some(t) != selected && !matches!((selected, t),
            (Some(Target::Squad(s)), Target::Start(other, _)) if s == other));
        for (target, outline, style) in [
            (hovered, &mut self.hover_ink, Style::Hovered),
            (selected, &mut self.selected_ink, Style::Selected),
        ] {
            let points = points(target);
            let mut key = DefaultHasher::new();
            matrix.map(|v| v.map(f32::to_bits)).hash(&mut key);
            eye.map(f32::to_bits).hash(&mut key);
            desk.session.world_rev().hash(&mut key);
            desk.layers.visible(scenario_edit::layers::LayerId::Structure).hash(&mut key);
            for (p, r) in &points {
                p.map(f32::to_bits).hash(&mut key);
                r.to_bits().hash(&mut key);
            }
            outline.update(key.finish(), size.map(|n| n.max(1.0) as u32), |o| {
                if points.is_empty() { return }
                o.enable_depth();
                for (p, r) in points {
                    for tri in dot_triangles(p, r * geometry::glyph_scale(eye, p)) {
                        o.push_clip(tri.map(|[x, y, z]| geometry::transform(&matrix, [x, y, z, 1.0])));
                    }
                }
                o.apply_visibility(|p| depth.visible_clip(p));
            });
            outline.draw(ui, rect, style);
        }
    }

    /// Put away, with the press it had.
    pub(crate) fn put_away(&mut self) {
        self.press = None;
    }

    pub(super) fn dragging(&self) -> bool {
        self.press.is_some_and(|p| p.moved)
    }
}

/// `at` as the place of `target`, for a drag.
fn put(target: Target, at: Vec3) -> StageAction {
    StageAction::Encounter(EncounterAction::Gesture { target, fields: vec![("position".into(), enc::Val::Vec3(at))] })
}

/// Its frame, while it is in hand. `free` is a pointer on the picture and
/// off every handle. Answers whether it took the pointer.
pub(crate) fn input(tool: &mut SquadInput, stage: &mut dyn Stage, pointer: &Pointer, press: Press, free: bool, size: [f32; 2]) -> bool {
    if press.cancel && let Some(held) = tool.press.take() {
        if held.moved {
            stage.dispatch(put(held.target, held.was));
            stage.dispatch(StageAction::Encounter(EncounterAction::EndGesture));
        }
        return true;
    }
    let pixel: [f32; 2] = std::array::from_fn(|i| pointer.uv[i] * size[i]);
    let inside = free && pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
    if press.pressed && inside {
        let desk = stage.desk();
        let Some(state) = desk.session.encounters() else { return false };
        let Some(target) = under(&desk, state, &pointer.camera, pointer.aspect, size, pixel) else {
            if press.double
                && desk.encounters.placing.is_none()
                && let Some(area) = area_under(&desk, state, &pointer.camera, pointer.aspect, size, pixel)
            {
                stage.dispatch(StageAction::Encounter(EncounterAction::Select(Some(area))));
                return true;
            }
            return place(stage, pointer, press.double);
        };
        let was = match target {
            Target::Position(..) => state.now.raw(target).map(enc::position_at),
            _ => state.now.raw(target).map(enc::start_position),
        };
        tool.press = was.map(|was| Held { target, from: pixel, was, moved: false });
        stage.dispatch(StageAction::Encounter(EncounterAction::Select(Some(target))));
    }
    let Some(mut held) = tool.press.take() else { return false };
    held.moved |= (pixel[0] - held.from[0]).hypot(pixel[1] - held.from[1]) > SLOP;
    // Off the level it stays where it was last.
    if held.moved && let Some(at) = on_level(stage, pointer) {
        stage.dispatch(put(held.target, at));
    }
    if !press.released {
        tool.press = Some(held);
        crate::perf::keep_drawing("squad drag");
    } else if held.moved {
        stage.dispatch(StageAction::Encounter(EncounterAction::EndGesture));
    }
    true
}

fn on_level(stage: &dyn Stage, pointer: &Pointer) -> Option<Vec3> {
    stage.desk().session.surface_hit_visible(&pointer.ray, stage.desk().layers)
}

/// A press on no spawn and no position puts there what is armed. With
/// nothing armed the press is the picture's.
fn place(stage: &mut dyn Stage, pointer: &Pointer, double: bool) -> bool {
    let desk = stage.desk();
    let Some(placing) = desk.encounters.placing else { return false };
    // The second press of a double click would put another in the same place.
    if double {
        return true;
    }
    let Some(at) = on_level(stage, pointer) else {
        stage.desk_mut().info("Press on the level: there is nothing to stand on there");
        return true;
    };
    let desk = stage.desk();
    let selected = desk.encounter_selected();
    let area = desk.session.encounters().and_then(|state| area_of(state, selected));
    let yaw = yaw_from(pointer.camera.eye(), at);
    let action = match (placing, squad_of(selected), area) {
        (Placing::Start, Some(squad), _) => EncounterAction::AddStart { squad, at, yaw },
        (Placing::Position, _, Some((zone, area))) => EncounterAction::AddPosition { zone, area, at },
        (Placing::Position, _, None) => {
            stage.desk_mut().info("Pick an area first: a firing point is part of one");
            return true;
        }
        (Placing::Squad | Placing::Start, ..) => EncounterAction::PlaceSquad { name: None, character: None, at, yaw },
    };
    stage.dispatch(StageAction::Encounter(action));
    true
}

impl ViewportView {
    /// The gizmo on the spawn or firing position selected with the Squad
    /// tool (docs/apps/studio/encounters.md): it moves either and turns a
    /// spawn, a whole drag as one undo step.
    pub(super) fn encounter_gizmo(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        let target = stage.desk().encounter_in_hand()?;
        let raw = stage.desk().session.encounters()?.now.raw(target)?;
        let (position, yaw, turns) = match target {
            Target::Start(..) => (enc::start_position(raw), enc::start_facing(raw)[0], true),
            Target::Position(..) => (enc::position_at(raw), 0.0, false),
            _ => return None,
        };
        let mut model = matrix(position, yaw);
        let start = model;
        let gizmo = ui.guizmo();
        gizmo.set_drawlist_window();
        gizmo.set_rect(origin[0], origin[1], size[0], size[1]);
        gizmo.set_orthographic(false);
        let slot = GizmoSurface::Viewport.index();
        gizmo_look::begin(&gizmo, size, self.handle[slot]);
        // A firing position has no facing: the gizmo moves it under Rotate too.
        let kind = if self.op == GizmoOp::Rotate && turns { GizmoOp::Rotate } else { GizmoOp::Translate };
        let op = match kind {
            GizmoOp::Rotate => Operation::ROTATE_Z,
            _ => Operation::TRANSLATE,
        };
        let mode = if self.local { Mode::Local } else { Mode::World };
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
            let (at, facing) = moved(kind, position, yaw, &model);
            let fields = if turns && facing != yaw {
                vec![("facing".to_owned(), enc::Val::Float(facing))]
            } else {
                vec![("position".to_owned(), enc::Val::Vec3(at))]
            };
            stage.dispatch(StageAction::Encounter(EncounterAction::Gesture { target, fields }));
            self.tools.squad.handles = true;
        }
        // Its own drag only: the pane and the pointer drag too.
        if !r.1 && std::mem::take(&mut self.tools.squad.handles) {
            stage.dispatch(StageAction::Encounter(EncounterAction::EndGesture));
        }
        Some(r)
    }
}

/// The encounters in world space, for the game to draw
/// (`super::world_marks`): each area's hull, each firing position's dot, the
/// selected squad's order, each spawn as a dot, the checks' rings and
/// the paired game's actors. The captions and the selected start's
/// facing stroke stay Studio's.
pub(super) fn world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    if !desk.encounters_open() {
        return;
    }
    let Some(state) = desk.session.encounters() else { return };
    if state.error.is_some() {
        return;
    }
    let selected = desk.encounter_selected();
    let squad = squad_of(selected);
    let area = area_of(state, selected);
    let e = &state.now;
    let shown = shown_areas(state, selected);
    for s in &shown {
        let corners = corners(desk, state, s);
        let on = area == Some((s.zone, s.area));
        let [r, g, b, _] = s.ink;
        if corners.len() >= 3 {
            if selected.is_some() && s.points {
                for pair in corners[1..].windows(2) {
                    marks.tri(corners[0], pair[0], pair[1], [r, g, b, AREA_FILL]);
                }
            }
            marks.polyline(&corners, true, [r, g, b, if on { 0.95 } else { 0.55 }], if on { 2.0 } else { 1.0 });
        } else if let [from, to] = corners[..] {
            marks.line(from, to, [r, g, b, 0.55], 1.0);
        }
    }
    for (z, zone) in e.zones.iter().enumerate() {
        for (p, raw) in zone.positions.iter().enumerate() {
            let at = enc::position_at(raw);
            if shows_point(state, &shown, selected, z, p) && visible(desk, zone, at) {
                marks.dot(at, POSITION_DOT, point_ink(&shown, z, raw));
            }
        }
    }
    for line in order_lines(state, selected) {
        let colour = line.ink();
        match line.set {
            AreaSet::Primary => marks.line(line.from, line.to, colour, 2.5),
            AreaSet::Secondary => {
                for (from, to) in order_dashes(line.from, line.to) {
                    marks.line(from, to, colour, 2.0);
                }
            }
        }
        marks.ring(line.to, POSITION_DOT * 2.0, colour, 1.5);
    }
    for (s, q) in e.squads.iter().enumerate() {
        let mine = squad == Some(s);
        for (i, raw) in q.starts.iter().enumerate() {
            let p = enc::start_position(raw);
            let picked = selected == Some(Target::Start(s, i));
            if !picked {
                let yaw = enc::start_facing(raw)[0];
                let tip = geometry::add(p, [yaw.cos() * FACING, yaw.sin() * FACING, 0.0]);
                let colour = if mine { theme::TEXT } else { start_ink(squad, s) };
                marks.line(p, tip, colour, 1.5);
            }
            marks.dot(p, SPAWN_DOT, start_ink(squad, s));
        }
    }
    if let Some(findings) = desk.encounter_findings_current() {
        for f in findings {
            let colour = match f.severity {
                enc::Severity::Error => theme::ERROR,
                enc::Severity::Warning => theme::WARN,
                enc::Severity::Info => continue,
            };
            if let Some(at) = f.at.filter(|_| shows_finding(state, &shown, selected, f.target)) {
                marks.ring(at, 0.3, colour, 1.5);
            }
        }
    }
    if desk.encounters.live.is_on() {
        let snap = desk.encounters.live.snapshot();
        for a in &snap.actors {
            let Some(p) = a.position else { continue };
            let mine = squad.is_some() && a.squad == squad;
            if let Some(b) = a.focus_position {
                marks.line(p, b, theme::WARN, 1.0);
            }
            marks.dot(p, SPAWN_DOT * 0.8, spawn_colour());
            marks.ring(p, SPAWN_DOT, if mine { theme::TEXT } else { theme::SHADOW }, 1.5);
        }
    }
}

/// The radius of a firing position's and a spawn's dot, world units
/// (glyphs: they grow with distance to keep their size on screen).
const POSITION_DOT: f32 = 0.08;
const SPAWN_DOT: f32 = 0.16;
/// How strongly an area of what is picked is filled, and how strongly the
/// starts of the squads that are not picked are drawn.
const AREA_FILL: f32 = 0.12;
const OTHERS: f32 = 0.45;

/// The colour of a start of squad `s` with `squad` picked.
fn start_ink(squad: Option<usize>, s: usize) -> [f32; 4] {
    let [r, g, b, a] = spawn_colour();
    [r, g, b, if squad.is_none_or(|picked| picked == s) { a } else { OTHERS }]
}

/// The colour of a firing point: its area's, as the picture has it.
fn point_ink(shown: &[Shown], z: usize, raw: &[u8]) -> [f32; 4] {
    let area = usize::try_from(enc::position_area(raw)).unwrap_or(usize::MAX);
    shown.iter().find(|s| (s.zone, s.area) == (z, area)).map_or_else(|| area_colour(z, area.min(64)), |s| s.ink)
}

/// Draw the encounters over the viewport image at `rect` (origin and size).
pub(super) fn overlay(ui: &Ui, desk: &Desk<'_>, cam: &Camera, rect: [f32; 4], by_game: bool) {
    if !desk.encounters_open() {
        return;
    }
    let Some(state) = desk.session.encounters() else { return };
    if state.error.is_some() {
        return;
    }
    let origin = [rect[0], rect[1]];
    let viewport_size = [rect[2], rect[3]];
    let aspect = viewport_size[0] / viewport_size[1].max(1.0);
    let project = |p: Vec3| cam.project(p, aspect).filter(|uv| uv.iter().all(|n| n.is_finite()));
    let pixels = |uv: [f32; 2]| [0, 1].map(|i| origin[i] + uv[i] * viewport_size[i]);
    let screen = |p: Vec3| project(p).map(pixels);
    let on_picture = |p: [f32; 2]| p.iter().all(|n| (0.0..=1.0).contains(n));
    let picture = Over::new(origin, viewport_size);
    let selected = desk.encounter_selected();
    let squad = squad_of(selected);
    let area = area_of(state, selected);
    let dl = ui.get_window_draw_list();
    let _clip = dl.push_clip_rect([rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]], true);
    let e = &state.now;
    // Areas' hulls, then their positions.
    let shown = shown_areas(state, selected);
    for s in shown.iter().filter(|_| !by_game) {
        let corners: Vec<[f32; 2]> = corners(desk, state, s).into_iter().filter_map(screen).collect();
        let on = area == Some((s.zone, s.area));
        let [r, g, b, _] = s.ink;
        let colour = [r, g, b, if on { 0.95 } else { 0.55 }];
        if corners.len() >= 3 {
            if selected.is_some() && s.points {
                for pair in corners[1..].windows(2) {
                    dl.add_triangle(corners[0], pair[0], pair[1], [r, g, b, AREA_FILL]).filled(true).build();
                }
            }
            let mut ring = corners.clone();
            ring.push(corners[0]);
            dl.add_polyline(ring, colour).thickness(if on { 2.0 } else { 1.0 }).build();
        } else if let [from, to] = corners[..] {
            dl.add_line(from, to, colour).thickness(1.0).build();
        }
    }
    for (z, zone) in e.zones.iter().enumerate().filter(|_| !by_game) {
        for (p, raw) in zone.positions.iter().enumerate() {
            let at = enc::position_at(raw);
            if !shows_point(state, &shown, selected, z, p) || !visible(desk, zone, at) {
                continue;
            }
            let colour = point_ink(&shown, z, raw);
            for tri in dot_triangles(at, POSITION_DOT * geometry::glyph_scale(cam.eye(), at)) {
                let [Some(a), Some(b), Some(c)] = tri.map(screen) else { continue };
                dl.add_triangle(a, b, c, colour).filled(true).build();
            }
        }
    }
    let routes = order_lines(state, selected);
    for line in routes.iter().filter(|_| !by_game) {
        if let (Some(from), Some(to)) = (project(line.from), project(line.to)) {
            match line.set {
                AreaSet::Primary => picture.lines(&[[from, to]], line.ink(), true),
                AreaSet::Secondary => picture.dashed(&[[from, to]], line.ink()),
            }
            picture.dots(&[to], line.ink());
        }
    }
    // The spawns: the character glyph, and the way each faces.
    for (s, q) in e.squads.iter().enumerate() {
        let mine = squad == Some(s);
        for (i, raw) in q.starts.iter().enumerate() {
            let picked = selected == Some(Target::Start(s, i));
            if by_game && !picked {
                continue;
            }
            let p = enc::start_position(raw);
            let Some(uv) = project(p) else { continue };
            let yaw = enc::start_facing(raw)[0];
            let tip = geometry::add(p, [yaw.cos() * FACING, yaw.sin() * FACING, 0.0]);
            if let Some(end) = project(tip) {
                if picked {
                    if let Some(tick) = facing_tick(uv, end, viewport_size) {
                        picture.lines(&[tick], t::TEXT, true);
                    }
                } else {
                    let colour = if mine { theme::TEXT } else { start_ink(squad, s) };
                    picture.trace(&[Some(uv), Some(end)], colour, false);
                }
            }
            if by_game {
                continue;
            }
            for tri in dot_triangles(p, SPAWN_DOT * geometry::glyph_scale(cam.eye(), p)) {
                let [Some(a), Some(b), Some(c)] = tri.map(screen) else { continue };
                dl.add_triangle(a, b, c, start_ink(squad, s)).filled(true).build();
            }
        }
        if mine && let Some(c) = q.centre().and_then(screen) {
            dl.add_text([c[0] + 10.0, c[1] - 18.0], theme::TEXT, q.name());
        }
    }
    // The checks' findings that have a place: a ring round each.
    if let Some(findings) = desk.encounter_findings_current().filter(|_| !by_game) {
        for f in findings {
            let colour = match f.severity {
                enc::Severity::Error => theme::ERROR,
                enc::Severity::Warning => theme::WARN,
                enc::Severity::Info => continue,
            };
            if let Some(at) = f.at.filter(|_| shows_finding(state, &shown, selected, f.target)).and_then(screen) {
                dl.add_circle(at, 9.0, colour).thickness(1.5).build();
            }
        }
    }
    // The paired game's actors (Live AI): a disc where each stands, its
    // behaviour beside it, and a line to what it is looking at.
    if desk.encounters.live.is_on() {
        let snap = desk.encounters.live.snapshot();
        for a in &snap.actors {
            let Some(p) = a.position else { continue };
            let Some(at) = screen(p) else { continue };
            let mine = squad.is_some() && a.squad == squad;
            if !by_game {
                if let Some(b) = a.focus_position.and_then(screen) {
                    dl.add_line(at, b, theme::WARN).thickness(1.0).build();
                }
                dl.add_circle(at, 5.0, spawn_colour()).filled(true).build();
                dl.add_circle(at, 5.0, if mine { theme::TEXT } else { theme::SHADOW }).thickness(1.5).build();
            }
            if let Some(b) = &a.behavior {
                dl.add_text([at[0] + 8.0, at[1] - 7.0], if mine { theme::TEXT } else { theme::FAINT }, b);
            }
        }
    }
    let cursor = ui.cursor_screen_pos();
    for line in routes {
        if let Some(uv) = project(line.to).filter(|&uv| on_picture(uv)) {
            let [x, y] = pixels(uv);
            // Keep the roles apart when both sets name the same area.
            let dy = match line.set {
                AreaSet::Primary => -size::TOOL - space::ICON,
                AreaSet::Secondary => space::ICON,
            };
            picture.chip(ui, [x + space::WORD, y + dy], &line.label(), line.ink());
        }
    }
    if let Some((s, squad)) = squad.and_then(|s| e.squads.get(s).map(|q| (s, q))) {
        for (i, start) in squad.starts.iter().enumerate() {
            if let Some(uv) = project(enc::start_position(start)).filter(|&uv| on_picture(uv)) {
                let at = pixels(uv);
                let ink = if selected == Some(Target::Start(s, i)) { t::ACCENT } else { spawn_colour() };
                picture.numbered(ui, at, number_at(at), &(i + 1).to_string(), ink);
            }
        }
    }
    ui.set_cursor_screen_pos(cursor);
}

#[cfg(test)]
mod tests {
    use scenario_edit::geometry::{Ray, Tri};

    use super::*;
    use crate::app::level_tab::LevelTab;
    use crate::app::shell_tests::Temp;
    use crate::app::{Action, App};

    #[test]
    fn the_hull_goes_round_the_outside_points() {
        let p = |x: f32, y: f32| [x, y, 1.0];
        let h = hull(&[p(0.0, 0.0), p(2.0, 0.0), p(1.0, 1.0), p(2.0, 2.0), p(0.0, 2.0), p(1.0, 0.0)]);
        assert_eq!(h, [p(0.0, 0.0), p(2.0, 0.0), p(2.0, 2.0), p(0.0, 2.0)]);
        assert_eq!(hull(&[p(0.0, 0.0), p(0.0, 0.0), p(3.0, 0.0)]), [p(0.0, 0.0), p(3.0, 0.0)]);
    }

    const SIZE: [f32; 2] = [1600.0, 900.0];

    /// The invented level's squads over a floor, with the tool in hand.
    fn level(t: &Temp) -> App {
        let map = t.0.join("arena.map");
        std::fs::write(&map, scenario_edit::fixture::fixture_with_encounters_at_end()).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.session.build_scenes = false;
        app.dispatch(Action::OpenSource(map));
        app.dispatch(Action::SetAllowGrowth(true));
        let c = |x: f32, y: f32| [x, y, 0.0];
        let n = [0.0, 0.0, 1.0];
        app.session.set_world_for_tests(vec![
            Tri { p: [c(-1e3, -1e3), c(1e3, -1e3), c(1e3, 1e3)], n },
            Tri { p: [c(-1e3, -1e3), c(1e3, 1e3), c(-1e3, 1e3)], n },
        ]);
        app.choose_level_tab(LevelTab::Encounters);
        app
    }

    /// The pointer over `at` on the picture.
    fn over(at: Vec3) -> Pointer {
        let camera = Camera { target: [12.0, 2.0, 0.0], distance: 30.0, ..Camera::default() };
        let aspect = SIZE[0] / SIZE[1];
        let uv = camera.project(at, aspect).expect("in the picture");
        let ray = Ray { origin: geometry::add(at, [0.0, 0.0, 50.0]), dir: [0.0, 0.0, -1.0] };
        Pointer { camera, ray, uv, aspect }
    }

    fn at_of(app: &App, target: Target) -> Vec3 {
        app.session.encounters().unwrap().now.raw(target).map(enc::start_position).unwrap()
    }

    #[test]
    fn picking_a_start_anchors_both_order_sets_to_it() {
        let t = Temp::new("squad-tool-order-lines");
        let mut app = level(&t);
        app.encounter_apply(EncounterAction::AddOrderArea {
            order: 0,
            set: AreaSet::Secondary,
            zone: 0,
            area: 0,
            kind: 0,
        }).unwrap();
        let mut tool = SquadInput::default();
        let start = [12.0, 0.0, 0.0];
        assert!(input(&mut tool, &mut app, &over(start), Press::click(false), true, SIZE));
        assert_eq!(app.encounters.selected, Some(Target::Start(0, 1)));
        let state = app.session.encounters().unwrap();
        let lines = order_lines(state, app.encounters.selected);
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|line| line.from == start));
        assert_eq!(lines[0].to, [20.0, 8.0, 0.0]);
        assert_eq!(lines[0].label(), "Hold · back");
        assert_eq!(lines[1].to, [10.5, 5.0, 0.0]);
        assert_eq!(lines[1].label(), "Fall back · front");
        assert_eq!(order_lines(state, Some(Target::Squad(0)))[0].from, [11.0, 0.0, 0.0]);
        assert!(order_lines(state, Some(Target::Squad(1))).is_empty());
    }

    #[test]
    fn secondary_world_lines_have_gaps_and_bounded_geometry() {
        let from = [0.0; 3];
        let to = [2.0, 0.0, 0.0];
        let dashes: Vec<_> = order_dashes(from, to).collect();
        assert_eq!(dashes.len(), 3);
        assert_eq!(dashes[0].0, from);
        assert!(dashes.windows(2).all(|pair| pair[0].1[0] < pair[1].0[0]));
        assert!(dashes.last().unwrap().1[0] < to[0]);
        assert_eq!(order_dashes(from, from).count(), 0);
        assert_eq!(order_dashes(from, [1000.0, 0.0, 0.0]).count(), 64);
    }

    #[test]
    fn a_drag_moves_what_was_pressed_as_one_step_and_escape_puts_it_back() {
        let t = Temp::new("squad-tool-drag");
        let mut app = level(&t);
        let mut tool = SquadInput::default();
        let member = Target::Start(0, 0);
        let down = Press { pressed: true, ..Press::default() };
        assert!(input(&mut tool, &mut app, &over([10.0, 0.0, 0.0]), down, true, SIZE));
        assert_eq!(app.encounters.selected, Some(member));
        for x in [12.0, 14.0] {
            input(&mut tool, &mut app, &over([x, 4.0, 0.0]), Press::default(), true, SIZE);
        }
        assert!(tool.dragging());
        input(&mut tool, &mut app, &over([14.0, 4.0, 0.0]), Press { released: true, ..Press::default() }, true, SIZE);
        assert_eq!(at_of(&app, member), [14.0, 4.0, 0.0]);
        assert!(!tool.dragging() && !app.encounters.in_gesture());
        app.dispatch(Action::Undo);
        assert_eq!(at_of(&app, member), [10.0, 0.0, 0.0], "one step");

        input(&mut tool, &mut app, &over([10.0, 0.0, 0.0]), down, true, SIZE);
        input(&mut tool, &mut app, &over([14.0, 4.0, 0.0]), Press::default(), true, SIZE);
        input(&mut tool, &mut app, &over([14.0, 4.0, 0.0]), Press { cancel: true, ..Press::default() }, true, SIZE);
        assert_eq!(at_of(&app, member), [10.0, 0.0, 0.0]);
        assert!(!tool.dragging());
    }

    #[test]
    fn a_press_on_the_ground_puts_down_what_is_armed() {
        let t = Temp::new("squad-tool-place");
        let mut app = level(&t);
        let mut tool = SquadInput::default();
        let click = Press::click(false);
        // With nothing armed the press is the picture's.
        assert!(!input(&mut tool, &mut app, &over([14.0, 4.0, 0.0]), click, true, SIZE));
        app.encounter_apply(EncounterAction::Arm(Some(Placing::Squad))).unwrap();
        assert!(input(&mut tool, &mut app, &over([14.0, 4.0, 0.0]), click, true, SIZE));
        assert_eq!(app.encounters.selected, Some(Target::Start(2, 0)));
        // The next one goes into the squad it made, and a double click's
        // second press does not.
        assert_eq!(app.encounters.placing, Some(Placing::Start));
        assert!(input(&mut tool, &mut app, &over([15.0, 1.0, 0.0]), click, true, SIZE));
        assert!(input(&mut tool, &mut app, &over([16.0, -2.0, 0.0]), Press { double: true, ..click }, true, SIZE));
        assert_eq!(app.session.encounters().unwrap().now.squads[2].starts.len(), 2);
        assert_eq!(at_of(&app, Target::Start(2, 1)), [15.0, 1.0, 0.0]);
        // A firing point needs its area.
        app.encounter_apply(EncounterAction::Arm(Some(Placing::Position))).unwrap();
        let points = |app: &App| app.session.encounters().unwrap().now.zones[0].positions.len();
        input(&mut tool, &mut app, &over([16.0, -2.0, 0.0]), click, true, SIZE);
        assert_eq!(points(&app), 3);
        app.encounter_apply(EncounterAction::Select(Some(Target::Area(0, 1)))).unwrap();
        input(&mut tool, &mut app, &over([16.0, -2.0, 0.0]), click, true, SIZE);
        assert_eq!(points(&app), 4);
    }

    #[test]
    fn a_turn_sets_only_the_facing_and_a_move_only_the_position() {
        let m = matrix([1.0, 2.0, 3.0], 0.5);
        let dragged = matrix([4.0, 5.0, 6.0], 1.25);
        let (at, yaw) = moved(GizmoOp::Rotate, [1.0, 2.0, 3.0], 0.5, &dragged);
        assert_eq!(at, [1.0, 2.0, 3.0]);
        assert!((yaw - 1.25).abs() < 1e-4);
        let (at, yaw) = moved(GizmoOp::Translate, [1.0, 2.0, 3.0], 0.5, &dragged);
        assert!(at.iter().zip([4.0, 5.0, 6.0]).all(|(a, b)| (a - b).abs() < 1e-4));
        assert_eq!(yaw, 0.5);
        assert_eq!(&m[12..15], &[1.0, 2.0, 3.0]);
    }

    #[test]
    fn areas_take_the_palette_in_turn() {
        assert_ne!(area_colour(0, 0), area_colour(0, 1));
        assert_eq!(area_colour(0, 7), area_colour(0, 0));
    }
}
