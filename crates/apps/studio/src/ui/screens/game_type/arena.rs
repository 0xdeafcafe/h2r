//! The match camera is local to this page. In particular, framing a flag
//! neither selects it in the World nor moves the level editor's camera.

use rules::types::Type;
use scenario_edit::geometry::{Bounds, Camera, Gameplay, Ray, Vec3, add, normalize, scale, sub};
use scenario_edit::{BlockKind, Session};

use crate::app::game_setup::MatchView;
use crate::theme;
use crate::ui::kit::arena::{self, Frame, Pin};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, check};
use crate::ui::kit::feedback;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{Area, Len, Pad, Stick};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::text;
use crate::ui::shell::Cx;

pub(super) const STILL_SIZE: [u32; 2] = [320, 200];
pub(super) type Stills = [Option<dear_imgui_rs::TextureId>; 4];

#[derive(Default)]
pub(super) struct Arena {
    view: MatchView,
    key: Option<(u64, u64, Option<Type>)>,
    pixels: [u32; 2],
    points: Vec<Objective>,
    frames: Vec<Camera>,
    whole: Camera,
    camera: Camera,
    selected: Option<usize>,
    overhead: bool,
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

fn opposite(points: &[Objective], point: &Objective) -> Option<usize> {
    let other = match (point.kind, point.team) {
        (0, Some(0)) => 1,
        (0, Some(1)) => 0,
        _ => return None,
    };
    points.iter().position(|p| p.kind == 0 && p.team == Some(other))
}

/// See the near base from behind its flag, looking across the playing field.
/// The near stand sits low and to the right, with the far stand ahead of it.
fn across_bases(session: &Session, point: Vec3, far: Vec3, fallback: Camera) -> Camera {
    let [dx, dy, _] = sub(far, point);
    let span = dx.hypot(dy);
    if span < 1.0 {
        return fallback;
    }
    let across = [dx / span, dy / span, 0.0];
    let right = [across[1], -across[0], 0.0];
    let distance = (span * 0.16).clamp(5.0, 20.0);
    let offset = add(add(scale(across, -1.0), scale(right, -0.22)), [0.0, 0.0, 0.28]);
    let mut eye = add(point, scale(offset, distance));
    if let Some(collision) = session.collision() {
        let origin = add(point, [0.0, 0.0, 0.5]);
        let line = sub(eye, origin);
        let reach = line[0].hypot(line[1]).hypot(line[2]);
        let dir = normalize(line);
        if let Some((hit, _)) = collision.pick(&Ray { origin, dir }, |_| true)
            && hit < reach
        {
            if hit < 3.0 {
                return fallback;
            }
            eye = add(origin, scale(dir, hit - 0.5));
        }
    }
    let [x, y, z] = sub(far, eye);
    let mut camera = Camera {
        yaw: (-y).atan2(-x),
        pitch: ((-z).atan2(x.hypot(y)) + 0.07).clamp(-0.15, 0.18),
        distance,
        ..fallback
    };
    camera.target = add(eye, scale(camera.forward(), camera.distance));
    camera
}

fn focused(point: Vec3, whole: Camera) -> Camera {
    Camera { target: point, distance: (whole.distance * 0.25).clamp(3.0, 15.0), ..whole }
}

impl Arena {
    pub(super) fn flags(&mut self, ui: &dear_imgui_rs::Ui) {
        let tip = Tip::new("Flags", "Show the game type's objectives on the match picture");
        let mut flags = !self.hide_flags;
        check(ui, "match-flags", &tip, &mut flags, false, None);
        self.hide_flags = !flags;
    }

    pub(super) fn views(&mut self, ui: &dear_imgui_rs::Ui) {
        let has_base = |team| self.points.iter().any(|point| point.kind == 0 && point.team == Some(team));
        let both = self.key.is_some_and(|(_, _, game)| game == Some(Type::Ctf)) && has_base(0) && has_base(1);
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
                self.camera = self.frames.get(n).copied().unwrap_or_else(|| focused(point.at, self.whole));
            }
            Frame::Move { turn: [dx, dy], nearer } => {
                self.camera.orbit(dx, dy);
                self.camera.zoom(nearer.recip());
            }
        }
        if self.overhead {
            self.camera.pitch = 1.5;
        }
    }

    fn update(&mut self, level: &Session, game: Option<Type>, pixels: [u32; 2], aspect: f32) {
        let key = (level.world_rev(), level.placement_rev(), game);
        let changed = self.key != Some(key);
        if !changed && self.pixels == pixels {
            return;
        }
        self.pixels = pixels;
        if !changed {
            let followed = self.selected.is_none() && self.camera == self.whole;
            self.whole = overview(level, &self.points, aspect);
            if followed {
                self.frame(Frame::All);
            }
            return;
        }
        let new_match = self.key.is_none_or(|(world, _, kind)| world != key.0 || kind != game);
        let selected = self.selected.and_then(|i| self.points.get(i)).cloned();
        self.points = objectives(level, game);
        self.whole = overview(level, &self.points, aspect);
        self.frames = self.points.iter().map(|point| {
            let close = focused(point.at, self.whole);
            opposite(&self.points, point).map_or(close, |far| across_bases(level, point.at, self.points[far].at, close))
        }).collect();
        let next = if new_match {
            self.overhead = false;
            (game == Some(Type::Ctf)).then(|| self.points.iter().position(|p| p.kind == 0 && matches!(p.team, Some(0 | 1)))).flatten()
        } else {
            selected.and_then(|old| self.points.iter().position(|p| p.kind == old.kind && p.team == old.team && p.name == old.name))
        };
        self.frame(next.map_or(Frame::All, Frame::One));
        self.key = Some(key);
    }

    fn chips(&mut self, ui: &dear_imgui_rs::Ui, area: Area) {
        let pad = Pad::all(space::EDGE);
        let views = ["Perspective", "Overhead"];
        let index = usize::from(self.overhead);
        let tip = Tip::new("Camera", "See the match in perspective or from above");
        let width = ui.calc_text_size("Perspective")[0].ceil() + size::ICON + size::ARROW + 3.0 * space::ICON + 2.0 * space::EDGE;
        area.inset(Stick::BottomRight, [width, size::FIELD], pad)
            .overlay_controls(ui, "match-camera-controls", |area| {
                let view = Combo::new("match-camera", tip, views[index], area.width()).icon(Icon::Camera);
                if let Some(n) = view.choose(ui, &views, index) {
                    self.overhead = n == 1;
                    self.frame(self.selected.map_or(Frame::All, Frame::One));
                }
            });
        let Some(point) = self.selected.and_then(|i| self.points.get(i)) else { return };
        let Some(other) = opposite(&self.points, point) else { return };
        let (base, next) = if point.team == Some(0) { ("Red base", "Go to blue base") } else { ("Blue base", "Go to red base") };
        let jump = Button::new("match-other-base", next, "Frame the other team's flag stand").tone(Tone::Link);
        let base_w = ui.calc_text_size(base)[0].ceil() + size::ICON + 4.0 * space::ICON;
        let stand_w = ui.calc_text_size("Flag stand")[0].ceil() + 2.0 * space::ICON;
        let info_w = base_w + stand_w + jump.natural(ui) + space::EDGE;
        if info_w + width + 3.0 * space::EDGE > area.width() {
            return;
        }
        area.inset(Stick::BottomLeft, [info_w, size::CHIP], pad)
            .overlay_controls(ui, "match-base-controls", |area| {
                bar::glass(ui, area.size());
                let bits = area.columns(&[Len::Is(base_w), Len::Is(stand_w), Len::REST], 0.0);
                bits[0].draw(ui, |area| {
                    let ([x, y], _) = area.corners();
                    let name = x + size::ICON + 2.0 * space::ICON;
                    icon::draw_at(ui, Icon::Flag, [x + space::ICON, y + space::ICON], size::ICON, 1.0);
                    text(ui, &theme::paint(), name, y, area.height(), base_w - (name - x), t::TEXT, base);
                });
                bits[1].draw(ui, |area| {
                    let ([x, y], _) = area.corners();
                    text(ui, &theme::paint(), x + space::ICON, y, area.height(), stand_w - space::ICON, t::DIM, "Flag stand");
                });
                if bits[2].stick(Stick::Centre, [jump.natural(ui), size::button()]).draw(ui, |_| jump.show(ui)).unwrap_or(false) {
                    self.frame(Frame::One(other));
                }
            });
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, area: Area, hour: Option<i32>) -> Stills {
        let ui = cx.ui;
        let room = area.size();
        let Some(map) = cx.app.session.map_name().map(str::to_owned) else {
            self.view.close(cx.gpu);
            self.key = None;
            self.points.clear();
            self.frames.clear();
            self.selected = None;
            let (title, hint) = if cx.app.test_level_off().is_some() {
                ("Opening the level", "Its picture will appear here")
            } else {
                ("Choose a test level", "Pick a multiplayer level to see the match here")
            };
            feedback::empty(ui, "match-no-level", Icon::Level, title, hint, None, room);
            return [None; 4];
        };
        let name = cx.app.name_of_map(&map);
        let game = cx.app.presets_parsed().ir.as_ref().map(|ir| ir.header.uses.unwrap_or(ir.header.game_type));
        let scale = ui.io().display_framebuffer_scale();
        let pixels = [0, 1].map(|i| (room[i] * scale[i]).round().clamp(1.0, 8192.0) as u32);
        let aspect = pixels[0] as f32 / pixels[1] as f32;
        self.update(&cx.app.session, game, pixels, aspect);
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
            }
            return [None; 4];
        };
        let stands = self.selected.and_then(|i| opposite(&self.points, &self.points[i]).map(|other| [i, other]));
        let pins: Vec<_> = self.points.iter().enumerate().filter(|(index, _)| {
            !self.hide_flags && stands.is_none_or(|bases| bases.contains(index))
        }).filter_map(|(index, point)| {
            let at = self.camera.project(point.at, aspect)?;
            Some(Pin { index, at, name: &point.name, team: point.team, selected: self.selected == Some(index) })
        }).collect();
        let caption = match (stands, missing) {
            (_, Some(note)) => format!("{name} · {note}"),
            (Some(_), None) => String::new(),
            (None, None) => name,
        };
        let stage = arena::Arena { picture, caption: &caption, pins: &pins, objectives: self.points.len() };
        if let Some(frame) = stage.show(ui, room) {
            self.frame(frame);
        }
        self.chips(ui, area);
        let camera = self.selected.and_then(|n| self.frames.get(n).copied()).unwrap_or(self.whole);
        self.view.stills(cx.app, cx.gpu, camera, STILL_SIZE)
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

    #[test]
    fn a_flag_stand_view_sees_the_other_base_beyond_the_near_one() {
        let near = [0.0, 0.0, 0.0];
        let far = [100.0, 0.0, 0.0];
        let camera = across_bases(&Session::new(), near, far, Camera::default());
        let eye = camera.eye();
        assert!(eye[0] < near[0] && eye[2] > near[2]);
        let [near_x, near_y] = camera.project(near, 1.6).unwrap();
        let [far_x, far_y] = camera.project(far, 1.6).unwrap();
        assert!((far_x - 0.5).abs() < 0.001);
        assert!(near_x > far_x && near_y > far_y);
    }
}
