//! The Encounters editor in the viewport (docs/apps/studio/encounters.md,
//! "In the viewport"): each starting location as the character glyph
//! with a line the way it faces, each firing position as a small disc in
//! its area's colour, each area's hull round its positions, and the
//! selected squad's order as lines to the areas it sends the squad to.
//! A click picks a spawn or a position, or with a place tool armed adds
//! one where the pointer meets the level; the gizmo moves and turns the
//! selected one (`Viewport::encounter_gizmo`).
use dear_imgui_rs::Ui;
use scenario_edit::encounters::{self as enc, EncounterState, Target};
use scenario_edit::geometry::{self, Camera, Vec3};
use scenario_edit::marker_view::game_markers::look;

use super::desk::Desk;
use super::stage::Stage;
use super::{GizmoOp, Pointer, Press, StageAction};
use crate::app::encounters::{EncounterAction, Placing, yaw_from};
use crate::theme::{self, icon};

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
    super::cinematics::matrix(position, [yaw, 0.0, 0.0])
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

/// The lines of squad `squad`'s order: from the squad's spawns' centre to
/// each area's mean, primary ones first (`true`), then secondary.
pub fn order_lines(state: &EncounterState, squad: usize) -> Vec<(Vec3, Vec3, bool)> {
    let e = &state.now;
    let Some(s) = e.squads.get(squad) else { return Vec::new() };
    let (Some(from), Ok(order)) = (s.centre(), usize::try_from(s.order())) else {
        return Vec::new();
    };
    let Some(order) = e.orders.get(order) else { return Vec::new() };
    let mean = |r: &enc::AreaRef| {
        let z = e.zones.get(usize::try_from(r.zone).ok()?)?;
        z.area_mean(usize::try_from(r.area).ok()?)
    };
    let primary = order.primary.iter().filter_map(|r| Some((from, mean(r)?, true)));
    let secondary = order.secondary.iter().filter_map(|r| Some((from, mean(r)?, false)));
    primary.chain(secondary).collect()
}

/// Every spawn and firing position with where it is: what a click picks.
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
pub fn pick(state: &EncounterState, camera: &Camera, aspect: f32, size: [f32; 2], at: [f32; 2]) -> Option<Target> {
    pickable(state)
        .filter_map(|(t, p)| {
            let s = camera.project(p, aspect)?;
            let d = (s[0] * size[0] - at[0]).hypot(s[1] * size[1] - at[1]);
            (d <= PICK).then_some((t, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(t, _)| t)
}

/// The pointer while the Encounters tab is open: a place tool's click
/// adds where it meets the level; otherwise a click on a spawn or a
/// position selects it. Answers whether it took the pointer.
pub(crate) fn input(stage: &mut dyn Stage, pointer: &Pointer, press: Press, hovered: bool, size: [f32; 2]) -> bool {
    if !stage.desk().encounters_open() || stage.desk().encounters.hide {
        return false;
    }
    if press.cancel && stage.desk().encounters.placing.is_some() {
        stage.dispatch(StageAction::Encounter(EncounterAction::Arm(None)));
        return true;
    }
    let inside = hovered && pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
    if !press.pressed || !inside {
        return false;
    }
    let Some(state) = stage.desk().session.encounters() else { return false };
    let selected = stage.desk().encounter_selected();
    if let Some(placing) = stage.desk().encounters.placing {
        let Some(at) = stage.desk().session.surface_hit_visible(&pointer.ray, stage.desk().layers) else {
            stage.desk_mut().error("Encounters: the pointer is off the level: click a surface");
            return true;
        };
        let action = match placing {
            Placing::Start => squad_of(selected).map(|squad| EncounterAction::AddStart {
                squad,
                at,
                yaw: yaw_from(pointer.camera.eye(), at),
            }),
            Placing::Position => area_of(state, selected).map(|(zone, area)| EncounterAction::AddPosition { zone, area, at }),
        };
        match action {
            Some(a) => stage.dispatch(StageAction::Encounter(a)),
            None => stage.desk_mut().error(match placing {
                Placing::Start => "Encounters: select a squad to add a spawn to",
                Placing::Position => "Encounters: select an area to add a firing position to",
            }),
        }
        return true;
    }
    let px = [pointer.uv[0] * size[0], pointer.uv[1] * size[1]];
    match pick(state, &pointer.camera, pointer.aspect, size, px) {
        Some(t) => {
            stage.dispatch(StageAction::Encounter(EncounterAction::Select(Some(t))));
            true
        }
        None => false,
    }
}

/// The encounters in world space, for the game to draw
/// (`super::world_marks`): each area's hull, each firing position's dot, the
/// selected squad's order, each spawn as a dot and the line it faces
/// along, the checks' rings and the paired game's actors. The captions
/// (the squad's name, each actor's behaviour) stay Studio's.
pub(super) fn world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    if !desk.encounters_open() || desk.encounters.hide {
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
    for (z, zone) in e.zones.iter().enumerate() {
        for a in 0..zone.areas.len() {
            let points: Vec<Vec3> = zone.area_positions(a).into_iter().map(|p| enc::position_at(&zone.positions[p])).collect();
            let corners = hull(&points);
            let mut colour = area_colour(z, a);
            let on = area == Some((z, a));
            colour[3] = if on { 0.95 } else { 0.55 };
            let width = if on { 2.0 } else { 1.0 };
            if corners.len() >= 3 {
                marks.polyline(&corners, true, colour, width);
            } else if let [a, b] = corners[..] {
                marks.line(a, b, colour, 1.0);
            }
        }
        for (p, raw) in zone.positions.iter().enumerate() {
            let at = enc::position_at(raw);
            let a = usize::try_from(enc::position_area(raw)).unwrap_or(usize::MAX);
            let colour = area_colour(z, a.min(64));
            marks.dot(at, POSITION_DOT, colour);
            if selected == Some(Target::Position(z, p)) {
                marks.ring(at, POSITION_DOT * 2.5, theme::TEXT, 1.5);
            }
        }
    }
    if let Some(s) = squad {
        for (from, to, primary) in order_lines(state, s) {
            let colour = if primary { theme::ACCENT } else { theme::DIM };
            marks.line(from, to, colour, if primary { 2.0 } else { 1.0 });
            marks.ring(to, POSITION_DOT * 2.0, colour, 1.5);
        }
    }
    for (s, q) in e.squads.iter().enumerate() {
        let mine = squad == Some(s);
        for (i, raw) in q.starts.iter().enumerate() {
            let p = enc::start_position(raw);
            let yaw = enc::start_facing(raw)[0];
            let tip = geometry::add(p, [yaw.cos() * FACING, yaw.sin() * FACING, 0.0]);
            let picked = selected == Some(Target::Start(s, i));
            let colour = if picked || mine { theme::TEXT } else { spawn_colour() };
            marks.line(p, tip, colour, if picked { 2.0 } else { 1.5 });
            marks.dot(p, SPAWN_DOT, spawn_colour());
            if picked {
                marks.ring(p, SPAWN_DOT * 2.0, theme::TEXT, 1.5);
            }
        }
    }
    if let Some(findings) = desk.encounter_findings_current() {
        for f in findings {
            let colour = match f.severity {
                enc::Severity::Error => theme::ERROR,
                enc::Severity::Warning => theme::WARN,
                enc::Severity::Info => continue,
            };
            if let Some(at) = f.at {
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

/// Draw the encounters over the viewport image at `rect` (origin and size).
pub(super) fn overlay(ui: &Ui, desk: &Desk<'_>, cam: &Camera, rect: [f32; 4], by_game: bool) {
    if !desk.encounters_open() || desk.encounters.hide {
        return;
    }
    let Some(state) = desk.session.encounters() else { return };
    if state.error.is_some() {
        return;
    }
    let aspect = rect[2] / rect[3].max(1.0);
    let screen = |p: Vec3| cam.project(p, aspect).map(|[x, y]| [rect[0] + x * rect[2], rect[1] + y * rect[3]]);
    let selected = desk.encounter_selected();
    let squad = squad_of(selected);
    let area = area_of(state, selected);
    let dl = ui.get_window_draw_list();
    let _clip = dl.push_clip_rect([rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]], true);
    let e = &state.now;
    // Areas' hulls, then their positions.
    for (z, zone) in e.zones.iter().enumerate() {
        for a in 0..zone.areas.len() {
            let points: Vec<Vec3> = zone.area_positions(a).into_iter().map(|p| enc::position_at(&zone.positions[p])).collect();
            let corners: Vec<[f32; 2]> =
                hull(&points).into_iter().filter(|_| !by_game).filter_map(screen).collect();
            let mut colour = area_colour(z, a);
            let on = area == Some((z, a));
            colour[3] = if on { 0.95 } else { 0.55 };
            if corners.len() >= 3 {
                let mut ring = corners.clone();
                ring.push(corners[0]);
                dl.add_polyline(ring, colour).thickness(if on { 2.0 } else { 1.0 }).build();
            } else if let [a, b] = corners[..] {
                dl.add_line(a, b, colour).thickness(1.0).build();
            }
        }
        for (p, raw) in zone.positions.iter().enumerate() {
            let Some(at) = screen(enc::position_at(raw)).filter(|_| !by_game) else { continue };
            let a = usize::try_from(enc::position_area(raw)).unwrap_or(usize::MAX);
            let colour = area_colour(z, a.min(64));
            dl.add_circle(at, 3.5, colour).filled(true).build();
            if selected == Some(Target::Position(z, p)) {
                dl.add_circle(at, 6.5, theme::TEXT).thickness(1.5).build();
            }
        }
    }
    // The selected squad's order.
    if let Some(s) = squad {
        for (from, to, primary) in order_lines(state, s).into_iter().filter(|_| !by_game) {
            if let (Some(a), Some(b)) = (screen(from), screen(to)) {
                let colour = if primary { theme::ACCENT } else { theme::DIM };
                dl.add_line(a, b, colour).thickness(if primary { 2.0 } else { 1.0 }).build();
                dl.add_circle(b, 5.0, colour).thickness(1.5).build();
            }
        }
    }
    // The spawns: the character glyph, and the way each faces.
    let glyph_w = ui.calc_text_size(icon::USERS);
    for (s, q) in e.squads.iter().enumerate() {
        let mine = squad == Some(s);
        for (i, raw) in q.starts.iter().enumerate() {
            let p = enc::start_position(raw);
            let Some(at) = screen(p) else { continue };
            let yaw = enc::start_facing(raw)[0];
            let tip = geometry::add(p, [yaw.cos() * FACING, yaw.sin() * FACING, 0.0]);
            let picked = selected == Some(Target::Start(s, i));
            let colour = if picked || mine { theme::TEXT } else { spawn_colour() };
            if let Some(b) = screen(tip).filter(|_| !by_game) {
                dl.add_line(at, b, colour).thickness(if picked { 2.0 } else { 1.5 }).build();
            }
            if by_game {
                // The game draws the glyph and the facing line.
                continue;
            }
            dl.add_text([at[0] - glyph_w[0] * 0.5, at[1] - glyph_w[1] * 0.5], spawn_colour(), icon::USERS);
            if picked {
                dl.add_circle(at, glyph_w[0].max(glyph_w[1]) * 0.75, theme::TEXT).thickness(1.5).build();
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
            if let Some(at) = f.at.and_then(screen) {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hull_goes_round_the_outside_points() {
        let p = |x: f32, y: f32| [x, y, 1.0];
        let h = hull(&[p(0.0, 0.0), p(2.0, 0.0), p(1.0, 1.0), p(2.0, 2.0), p(0.0, 2.0), p(1.0, 0.0)]);
        assert_eq!(h, [p(0.0, 0.0), p(2.0, 0.0), p(2.0, 2.0), p(0.0, 2.0)]);
        assert_eq!(hull(&[p(0.0, 0.0), p(0.0, 0.0), p(3.0, 0.0)]), [p(0.0, 0.0), p(3.0, 0.0)]);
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
