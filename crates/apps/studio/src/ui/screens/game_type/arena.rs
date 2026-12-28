//! The match camera is local to this page. In particular, framing a flag
//! neither selects it in the World nor moves the level editor's camera.

use rules::types::Type;
use scenario_edit::geometry::{Bounds, Camera, Gameplay, Vec3};
use scenario_edit::{BlockKind, Session};

use crate::app::game_setup::MatchView;
use crate::ui::kit::arena::{self, Frame, Pin};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::end_at;
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Arena {
    view: MatchView,
    key: Option<(u64, u64, Option<Type>, [u32; 2])>,
    points: Vec<Objective>,
    whole: Camera,
    camera: Camera,
    selected: Option<usize>,
    hide_flags: bool,
}

#[derive(Clone, Debug)]
struct Objective {
    at: Vec3,
    team: Option<i64>,
    kind: i64,
    name: String,
}

fn team_name(team: Option<i64>, what: &str) -> String {
    match team {
        Some(0) => format!("Red {what}"),
        Some(1) => format!("Blue {what}"),
        Some(n) => format!("Team {} {what}", n + 1),
        None => format!("Neutral {what}"),
    }
}

/// Read the scenario's own markers. The shared Assault and CTF script
/// declares both sets of labels, so use the compiled header to separate them.
fn objectives(session: &Session, game: Option<Type>) -> Vec<Objective> {
    let mut points = Vec::new();
    let mut hills = [Bounds::EMPTY; 8];
    for marker in session.markers().iter().filter(|m| m.block == BlockKind::NetgameFlags) {
        let fields = Gameplay::of(session.scenario(), marker);
        let Some(kind) = fields.flag_type else { continue };
        let team = fields.team.filter(|n| (0..8).contains(n));
        let name = match (game, kind) {
            (Some(Type::Ctf), 0) => team_name(team, "flag"),
            (Some(Type::Ctf), 1) => team_name(team, "return"),
            (Some(Type::Assault), 2) => team_name(team, "bomb"),
            (Some(Type::Assault), 3) => team_name(team, "bomb plate"),
            (Some(Type::Oddball), 4) => "Oddball".to_owned(),
            (Some(Type::Territories), 10) => "Territory".to_owned(),
            (Some(Type::Koth), 11..=18) => {
                hills[(kind - 11) as usize].add(marker.position);
                continue;
            }
            _ => continue,
        };
        points.push(Objective { at: marker.position, team, kind, name });
    }
    for (n, b) in hills.into_iter().enumerate().filter(|(_, b)| !b.is_empty()) {
        points.push(Objective { at: b.center(), team: None, kind: 11 + n as i64, name: format!("Hill {}", n + 1) });
    }
    points.sort_by_key(|p| (p.kind, p.team.unwrap_or(8)));
    points
}

/// The same team order as the game. A return zone is optional in CTF:
/// without it the team scores at its own flag stand.
fn warning(game: Option<Type>, points: &[Objective]) -> Option<&'static str> {
    if game != Some(Type::Ctf) {
        return None;
    }
    let has = |team| points.iter().any(|p| p.kind == 0 && p.team == Some(team));
    match (has(0), has(1)) {
        (false, false) => Some("No red or blue flag stand"),
        (false, true) => Some("No red flag stand"),
        (true, false) => Some("No blue flag stand"),
        _ => None,
    }
}

fn overview(session: &Session, points: &[Objective], aspect: f32) -> Camera {
    let mut bounds = Bounds::EMPTY;
    for p in points {
        bounds.add(p.at);
    }
    if bounds.is_empty() || bounds.radius() < 1.0 {
        return Camera::frame_play(&session.opening_bounds(), aspect);
    }
    // Fit the objectives, leaving room for their names.
    let first = Camera::frame_play(&bounds, aspect);
    Camera::fit_view(&bounds, aspect, first.yaw, first.pitch, [0.72, 0.60])
}

impl Arena {
    pub(super) fn flags(&mut self, ui: &dear_imgui_rs::Ui) {
        let flags = Tool::new("match-flags", Icon::Flag, "Flags", "Show the game type's objectives on the match picture");
        if flags.switch(!self.hide_flags).show(ui) {
            self.hide_flags = !self.hide_flags;
        }
    }

    pub(super) fn views(&mut self, ui: &dear_imgui_rs::Ui) {
        let has_base = |team| self.points.iter().any(|point| point.kind == 0 && point.team == Some(team));
        let both = self.key.as_ref().is_some_and(|(_, _, game, _)| *game == Some(Type::Ctf)) && has_base(0) && has_base(1);
        let overview = if both { "Both bases" } else { "Overview" };
        let views: Vec<_> = std::iter::once(overview).chain(self.points.iter().map(|p| p.name.as_str())).collect();
        let on = self.selected.map_or(0, |n| n + 1);
        let words = views.get(on).copied().unwrap_or(overview);
        let tip = Tip::new("View", "Frame the whole match or a single objective");
        bar::word(ui, "View");
        let combo = Combo::new("match-view", tip, words, size::COMBO_MIN).off(self.points.is_empty().then_some("The level has no objective to frame here"));
        if let Some(n) = bar::centred(ui, size::field(), || combo.choose(ui, &views, on)) {
            self.frame(n.checked_sub(1).map_or(Frame::All, Frame::One));
        }
    }

    fn frame(&mut self, action: Frame) {
        match action {
            Frame::All => {
                self.camera = self.whole;
                self.selected = None;
            }
            Frame::Next if !self.points.is_empty() => {
                let index = self.selected.map_or(0, |n| (n + 1) % self.points.len());
                self.frame(Frame::One(index));
            }
            Frame::Next => {}
            Frame::One(n) => {
                let Some(point) = self.points.get(n) else { return };
                self.selected = Some(n);
                self.camera = Camera { target: point.at, distance: (self.whole.distance * 0.25).clamp(3.0, 15.0), ..self.whole };
            }
            Frame::Move { turn: [dx, dy], nearer } => {
                self.camera.orbit(dx, dy);
                self.camera.zoom(nearer.recip());
            }
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, height: f32, hour: Option<i32>) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let room = [cx.room[0].max(1.0), height.max(1.0)];
        let Some(map) = cx.app.session.map_name().map(str::to_owned) else {
            self.view.close(cx.gpu);
            self.key = None;
            let (title, hint) = if cx.app.test_level_off().is_some() {
                ("Opening the level", "Its picture will appear here")
            } else {
                ("Choose a test level", "Pick a multiplayer level to see the match here")
            };
            feedback::empty(ui, "match-no-level", Icon::Level, title, hint, None, room);
            end_at(ui, [x, y + height]);
            return;
        };
        let name = cx.app.name_of_map(&map);
        let game = cx.app.presets_parsed().ir.as_ref().map(|ir| ir.header.uses.unwrap_or(ir.header.game_type));
        let scale = ui.io().display_framebuffer_scale();
        let pixels = [0, 1].map(|i| (room[i] * scale[i]).round().clamp(1.0, 8192.0) as u32);
        let aspect = pixels[0] as f32 / pixels[1] as f32;
        let level = &cx.app.session;
        let key = (level.world_rev(), level.placement_rev(), game, pixels);
        if self.key != Some(key) {
            self.points = objectives(level, game);
            self.whole = overview(level, &self.points, aspect);
            self.frame(Frame::All);
            self.key = Some(key);
        }
        let missing = warning(game, &self.points);
        let Some(picture) = self.view.draw(cx.app, cx.studio, cx.gpu, self.camera, pixels, hour) else {
            let pic = cx.app.test_level_picture(&map);
            if let Some(pic) = pic
                && let Some(tex) = cx.studio.map_list.picture(cx.gpu, "match-menu-picture", &pic)
            {
                let note = missing.unwrap_or("Menu picture only");
                arena::photograph(ui, room, (tex, [pic.width, pic.height]), &format!("{name} · {note}"));
            } else {
                feedback::empty(ui, "match-no-picture", Icon::Level, &name, missing.unwrap_or("No picture is available for this level"), None, room);
                end_at(ui, [x, y + height]);
            }
            return;
        };
        let pins: Vec<_> = self.points.iter().enumerate().filter(|_| !self.hide_flags).filter_map(|(index, point)| {
            let at = self.camera.project(point.at, aspect)?;
            Some(Pin { index, at, name: &point.name, team: point.team, selected: self.selected == Some(index) })
        }).collect();
        let caption = missing.map_or_else(|| name.clone(), |note| format!("{name} · {note}"));
        let stage = arena::Arena { picture, caption: &caption, pins: &pins, objectives: self.points.len() };
        if let Some(frame) = stage.show(ui, room) {
            self.frame(frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flag(team: i64, x: f32) -> Objective {
        Objective { at: [x, 0.0, 0.0], team: Some(team), kind: 0, name: team_name(Some(team), "flag") }
    }

    #[test]
    fn a_return_zone_does_not_replace_a_missing_stand() {
        let mut points = [flag(0, -15.0), flag(1, 15.0)];
        assert_eq!(warning(Some(Type::Ctf), &points), None);
        points[1].kind = 1;
        assert_eq!(warning(Some(Type::Ctf), &points), Some("No blue flag stand"));
        assert_eq!(warning(Some(Type::Assault), &points), None);
    }

    #[test]
    fn framing_a_marker_centres_its_projection_and_fit_restores_the_pair() {
        let points = vec![flag(0, -15.0), flag(1, 15.0)];
        let mut bounds = Bounds::EMPTY;
        points.iter().for_each(|p| bounds.add(p.at));
        let whole = Camera::frame_play(&bounds, 1.5);
        let mut arena = Arena { points, whole, ..Default::default() };
        arena.frame(Frame::Next);
        assert_eq!(arena.selected, Some(0));
        arena.frame(Frame::Next);
        assert_eq!(arena.selected, Some(1));
        let centre = arena.camera.project(arena.points[1].at, 1.5).unwrap();
        assert!(centre.iter().all(|v| (v - 0.5).abs() < 0.001));
        arena.frame(Frame::All);
        assert_eq!(arena.camera, whole);
        assert_eq!(arena.selected, None);
    }
}
