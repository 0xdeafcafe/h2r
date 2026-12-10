//! The Firefight and Siege tools in the viewport
//! (docs/apps/studio/game-setup.md, "In the World"): while the tool is the
//! Map home's and its overlay is on, Firefight's drops are numbered rings
//! with the arrivals their squads ask for, defend points a shield in
//! their team's colour, cover a small square and crates a box; Siege's
//! sites are rings with their phase, the goal a double ring, each
//! phase's spawns a dot in the attacker's or defender's colour and the
//! gates a bar. The phase the timeline shows is drawn full, the rest
//! faint.
use dear_imgui_rs::Ui;
use scenario_edit::geometry::Camera;
use scenario_edit::{BlockKind, LabelKind};

use crate::app::App;
use crate::app::game_setup::firefight::{self as ff, SupplyKind};
use crate::app::level_tab::LevelTab;
use crate::theme::{self, icon};

const RED: [f32; 4] = [0.90, 0.33, 0.30, 1.0];
const BLUE: [f32; 4] = [0.35, 0.58, 0.95, 1.0];
const DROP: [f32; 4] = [0.95, 0.62, 0.25, 1.0];
const CRATE: [f32; 4] = [0.55, 0.85, 0.45, 1.0];

fn faded(c: [f32; 4], on: bool) -> [f32; 4] {
    if on { c } else { [c[0], c[1], c[2], 0.35] }
}

/// Whether the overlay is on, for the tab shown.
fn on(app: &App) -> bool {
    let tab = app.level_tab();
    let current = app.session.map_name();
    match tab {
        Some(LevelTab::Firefight) => {
            let t = &app.game_setup.firefight;
            t.overlay && t.map.as_deref() == current
        }
        Some(LevelTab::Siege) => {
            let t = &app.game_setup.siege;
            t.overlay && t.map.as_deref() == current
        }
        _ => false,
    }
}

/// The tools' marks in world space, for the game to draw
/// (`super::world_marks`): Firefight's drops as rings, defend points as
/// dots in their team's colour, cover as small dots and crates as boxes;
/// Siege's sites as rings, the goal as a double ring, spawns as dots in
/// the attacker's or defender's colour and gates as posts. The phase the
/// timeline shows is drawn full, the rest faint. The captions stay
/// Studio's.
pub(super) fn world(app: &App, marks: &mut super::world_marks::Marks) {
    if !on(app) {
        return;
    }
    if app.level_tab() == Some(LevelTab::Firefight) {
        let t = &app.game_setup.firefight;
        for (_, kind, at, _, team) in ff::places(app) {
            match kind {
                LabelKind::Drop => marks.ring(at, 0.45, DROP, 2.0),
                LabelKind::Base => marks.dot(at, 0.2, if team == 0 { RED } else { BLUE }),
                _ => marks.dot(at, 0.07, theme::DIM),
            }
        }
        for (i, s) in t.supplies.iter().enumerate() {
            let width = if t.selected == Some(i) { 2.5 } else { 1.5 };
            let [x, y, z] = s.at;
            marks.aabb([x - 0.3, y - 0.3, z], [x + 0.3, y + 0.3, z + 0.6], CRATE, width);
        }
        return;
    }
    let t = &app.game_setup.siege;
    let l = &t.layout;
    let last = l.phases();
    let flag = |i: u32| app.siege_position(BlockKind::NetgameFlags, i);
    for (i, phase) in &l.sites {
        let Some(p) = flag(*i) else { continue };
        marks.ring(p, 0.5, faded(theme::ACCENT, *phase == t.phase), 2.0);
    }
    if let Some(p) = l.goal.and_then(flag) {
        let c = faded(theme::WARN, t.phase == last);
        marks.ring(p, 0.5, c, 2.0);
        marks.ring(p, 0.75, c, 1.5);
    }
    for (list, colour) in [(&l.attack, RED), (&l.defend, BLUE)] {
        for (i, phase) in list.iter() {
            let Some(p) = app.siege_position(BlockKind::StartingLocations, *i) else { continue };
            marks.dot(p, 0.14, faded(colour, *phase == t.phase));
        }
    }
    for b in &l.barriers {
        let Some(p) = app.siege_position(b.block, b.index) else { continue };
        marks.line(p, [p[0], p[1], p[2] + 1.0], faded(theme::WARN, b.phase == t.phase), 4.0);
    }
}

pub(super) fn overlay(ui: &Ui, app: &App, cam: &Camera, rect: [f32; 4], by_game: bool) {
    let tab = app.level_tab();
    if !on(app) {
        return;
    }
    let aspect = rect[2] / rect[3].max(1.0);
    let screen = |p: [f32; 3]| cam.project(p, aspect).map(|[x, y]| [rect[0] + x * rect[2], rect[1] + y * rect[3]]);
    let dl = ui.get_window_draw_list();
    let _clip = dl.push_clip_rect([rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]], true);
    let label = |at: [f32; 2], colour: [f32; 4], text: &str| {
        dl.add_text([at[0] + 1.0, at[1] + 1.0], theme::SHADOW, text);
        dl.add_text(at, colour, text);
    };
    if tab == Some(LevelTab::Firefight) {
        let t = &app.game_setup.firefight;
        let mut drop = 0;
        for (_, kind, at, _, team) in ff::places(app) {
            let Some(p) = screen(at) else { continue };
            match kind {
                LabelKind::Drop => {
                    drop += 1;
                    if !by_game {
                        dl.add_circle(p, 10.0, DROP).thickness(2.0).build();
                    }
                    let arrivals: Vec<&str> = ff::arrivals_at(&t.waves, drop - 1)
                        .into_iter()
                        .map(|a| match a {
                            firefight::Arrival::Auto => "auto",
                            firefight::Arrival::Foot => "foot",
                            firefight::Arrival::Ship => "ship",
                            firefight::Arrival::Pod => "pod",
                        })
                        .collect();
                    let mut text = format!("Drop {drop}");
                    if !arrivals.is_empty() {
                        text = format!("{text} · {}", arrivals.join(", "));
                    }
                    label([p[0] + 13.0, p[1] - 7.0], DROP, &text);
                }
                LabelKind::Base => {
                    let c = if team == 0 { RED } else { BLUE };
                    if !by_game {
                        dl.add_circle(p, 9.0, c).filled(true).build();
                        label([p[0] - 4.0, p[1] - 7.0], theme::TEXT, icon::SHIELD);
                    }
                    let home = if team == t.home { "Defend · home" } else { "Defend" };
                    label([p[0] + 12.0, p[1] - 7.0], c, home);
                }
                _ => {
                    if !by_game {
                        dl.add_rect([p[0] - 4.0, p[1] - 4.0], [p[0] + 4.0, p[1] + 4.0], theme::DIM).filled(true).build();
                    }
                }
            }
        }
        for (i, s) in t.supplies.iter().enumerate() {
            let Some(p) = screen(s.at) else { continue };
            let on = t.selected == Some(i);
            if !by_game {
                dl.add_rect([p[0] - 6.0, p[1] - 6.0], [p[0] + 6.0, p[1] + 6.0], CRATE).thickness(if on { 2.5 } else { 1.5 }).build();
            }
            let word = if s.kind == SupplyKind::Weapon { "Weapons" } else { "Ammo" };
            label([p[0] + 9.0, p[1] - 7.0], CRATE, word);
        }
        return;
    }
    let t = &app.game_setup.siege;
    let l = &t.layout;
    let last = l.phases();
    let flag = |i: u32| app.siege_position(BlockKind::NetgameFlags, i).and_then(&screen);
    for (i, phase) in &l.sites {
        let Some(p) = flag(*i) else { continue };
        let c = faded(theme::ACCENT, *phase == t.phase);
        if !by_game {
            dl.add_circle(p, 11.0, c).thickness(2.0).build();
        }
        label([p[0] + 14.0, p[1] - 7.0], c, &format!("Site · phase {}", phase + 1));
    }
    if let Some(p) = l.goal.and_then(flag) {
        let c = faded(theme::WARN, t.phase == last);
        if !by_game {
            dl.add_circle(p, 11.0, c).thickness(2.0).build();
            dl.add_circle(p, 16.0, c).thickness(1.5).build();
        }
        label([p[0] + 19.0, p[1] - 7.0], c, "Goal");
    }
    for (list, colour) in [(&l.attack, RED), (&l.defend, BLUE)] {
        for (i, phase) in list.iter() {
            let Some(p) = app.siege_position(BlockKind::StartingLocations, *i).and_then(&screen) else { continue };
            if !by_game {
                dl.add_circle(p, 5.0, faded(colour, *phase == t.phase)).filled(true).build();
            }
        }
    }
    for b in &l.barriers {
        let Some(p) = app.siege_position(b.block, b.index).and_then(&screen) else { continue };
        let c = faded(theme::WARN, b.phase == t.phase);
        if !by_game {
            dl.add_rect([p[0] - 10.0, p[1] - 3.0], [p[0] + 10.0, p[1] + 3.0], c).filled(true).build();
        }
        label([p[0] + 13.0, p[1] - 7.0], c, &format!("Gate · opens phase {}", b.phase + 1));
    }
}
