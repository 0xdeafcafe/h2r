//! The picture: the level, seen through the shot at the playhead, from
//! anywhere, or from anywhere with the shot in the corner. While it looks
//! through the shot and the lock is on, moving the view moves the shot's
//! camera. The cast of a package cinematic is drawn in it, in their poses.

use std::cell::RefCell;

use dear_imgui_rs::{MouseButton, Ui};
use scenario_edit::geometry::{Camera, Vec3};

use ::workspace::cinematic::{Cinematic as Document, Player};
use ::workspace::cinematic::timeline::Kind;

use super::{act, change, drops, game, own};
use crate::app::cinematics::acts::{self, Hand};
use crate::app::cinematics::authored::{self, Edit, Pick};
use crate::app::cinematics::{See, camera_at, lanes, lens_at, line, sheet, timeline as script};
use crate::app::{Action, App, CinematicAction};
use crate::camera::Controller;
use crate::theme;
use crate::ui::kit::layout::{Area, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{bar, drag, touch};
use crate::ui::shell::Cx;
use crate::viewport::cinematics::framing;
use crate::viewport::ghost::{self, Person};

/// The letterbox on the stage, kept clear of the picture's caption chips.
const BAR: f32 = 24.0;
/// The share of the picture inside the two guides.
const SAFE: [f32; 2] = [0.9, 0.8];
/// The shot's picture in the corner of the level.
const CORNER: [f32; 2] = [256.0, 144.0];
/// The least the view moves for the shot's camera to move with it.
const LEAST: f32 = 1e-4;

/// The view of the level from before the picture looked through the shot,
/// and the map it is of.
struct Free {
    map: Option<String>,
    camera: Camera,
}

thread_local! {
    static FREE: RefCell<Option<Free>> = const { RefCell::new(None) };
}

/// What the window does while another page is in front: the level has its
/// view back, nothing of the cinematic is heard, and what another page may
/// change is read again next time.
pub(in crate::ui) fn away(app: &mut App, control: &mut Controller) {
    rest(app, control);
    app.cinematic_hush();
    app.cinematics.troupe.rest();
}

/// Give the level the view it had before the picture looked through a shot.
fn rest(app: &mut App, control: &mut Controller) {
    if let Some(free) = FREE.take()
        && free.map.as_deref() == app.session.map_name()
    {
        *app.session.camera_mut() = free.camera;
        control.reset();
    }
}

/// The view of the level itself, whatever the picture looks through.
pub(super) fn level_view(app: &App) -> Camera {
    borrowed_world_camera(app).unwrap_or(*app.session.camera())
}

pub(in crate::ui) fn borrowed_world_camera(app: &App) -> Option<Camera> {
    FREE.with_borrow(|free| free.as_ref().filter(|f| f.map.as_deref() == app.session.map_name()).map(|f| f.camera))
}

/// Look at `at` from near by, in the view of the level.
pub(super) fn go(app: &mut App, at: Vec3) {
    const ROUND: f32 = 1.5;
    FREE.with_borrow_mut(|free| match free {
        // The picture looks through a shot: the view it goes back to.
        Some(free) => free.camera = crate::camera::frame_sphere(&free.camera, at, ROUND),
        None => {
            let camera = crate::camera::frame_sphere(app.session.camera(), at, ROUND);
            *app.session.camera_mut() = camera;
        }
    });
}

/// Where a camera is, where it looks (yaw, pitch and roll) and its lens in
/// degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Eye {
    pub at: Vec3,
    pub turn: Vec3,
    pub lens: f32,
}

/// The document whose shots the picture shows: the package's, or the one
/// made of the disc's own cutscene, which nobody changes.
fn filmed(app: &App) -> Option<&Document> {
    let tool = &app.cinematics;
    match tool.shown_authored() {
        Some(i) => tool.authored.docs.get(i),
        None => tool.disc.disc().map(|d| &d.doc),
    }
}

/// The document the picture shows: [`filmed`], the package's with what its
/// calls do.
fn shown(app: &App) -> Option<&Document> {
    app.cinematics.disc.called().map(|d| &d.doc).or_else(|| filmed(app))
}

/// The camera of the shown cinematic at `tick`.
pub(super) fn eye(app: &App, tick: u32) -> Option<Eye> {
    if let Some(eye) = filmed(app).and_then(|doc| eye_in(doc, tick)) {
        return Some(eye);
    }
    if app.cinematics.shown_authored().is_some() {
        return None;
    }
    let tool = &app.cinematics;
    let placed = tool.camera_at_tick(tick)?;
    Some(Eye { at: placed.position, turn: placed.orientation, lens: lens_at(&tool.row()?.timeline, tick) })
}

/// Where the camera of `doc` is at `tick`.
pub(super) fn eye_in(doc: &Document, tick: u32) -> Option<Eye> {
    let view = Player::new(doc).ok()?.at(f64::from(tick)).camera?;
    let lens = view.fov.map_or(crate::camera::DEFAULT_FOV, |f| f as f32);
    Some(Eye { at: view.position.map(|v| v as f32), turn: view.turn.map(|v| v as f32), lens })
}

/// Where the people of the shown cinematic stand at `tick`.
pub(super) fn stands(app: &App, tick: u32) -> Vec<Vec3> {
    if let Some(doc) = shown(app) {
        let frame = Player::new(doc).map(|p| p.at(f64::from(tick)));
        return frame.map(|f| f.actors.iter().map(|a| a.position.map(|v| v as f32)).collect()).unwrap_or_default();
    }
    let tool = &app.cinematics;
    let flags = tool.level().map_or(&[][..], |l| l.flags.as_slice());
    tool.piece().map(|p| p.actors.iter().filter_map(|a| Some(a.stand_at(tick, flags)?.position)).collect()).unwrap_or_default()
}

fn camera_of(eye: Eye, aspect: f32) -> Option<Camera> {
    let mut camera = camera_at(eye.at, eye.turn)?;
    camera.fov_y = crate::camera::drawn_vertical(crate::camera::vertical_of(eye.lens), aspect);
    Some(camera)
}

/// Whether the view went from `a` to `b` by more than rounding.
pub(in crate::ui::screens) fn went(a: &Camera, b: &Camera) -> bool {
    let far = |p: Vec3, q: Vec3| p.iter().zip(q).any(|(p, q)| (p - q).abs() > LEAST);
    far(a.eye(), b.eye()) || far(a.forward(), b.forward())
}

/// Whether nothing moves the view any more: no button is held, and it does
/// not glide.
pub(in crate::ui::screens) fn at_rest(cx: &Cx<'_, '_>) -> bool {
    let view = &cx.studio.viewport;
    let down = [MouseButton::Left, MouseButton::Right, MouseButton::Middle].into_iter().any(|b| cx.ui.is_mouse_down(b));
    !down && !view.steering() && !view.camera.moving()
}

/// The two guides inside the picture at `rect` (`[x, y, w, h]`), as
/// corners: what a television of the time always showed, and where words
/// were safe.
fn guides(rect: [f32; 4]) -> [[[f32; 2]; 2]; 2] {
    SAFE.map(|share| {
        let (dx, dy) = (rect[2] * (1.0 - share) * 0.5, rect[3] * (1.0 - share) * 0.5);
        [[rect[0] + dx, rect[1] + dy], [rect[0] + rect[2] - dx, rect[1] + rect[3] - dy]]
    })
}

/// What moving the view does to the shot at the playhead, or why nothing.
fn hand(app: &App) -> Result<(), &'static str> {
    if app.cinematics.held {
        return Err("The lock is off: the view comes back to the shot");
    }
    if app.cinematics.preview.is_some() {
        return Err("It is playing");
    }
    match own(app) {
        Some((doc, line)) => match acts::hand(doc, &line, app.cinematics.shown_tick()) {
            Hand::Off(why) => Err(why),
            Hand::Point(_) | Hand::Clip(_) => Ok(()),
        },
        None if point(app).is_none() => Err("This shot is not from a camera point"),
        None => Ok(()),
    }
}

/// The camera point the level's own is at.
fn point(app: &App) -> Option<usize> {
    let tool = &app.cinematics;
    let level = tool.level()?;
    let setups = lanes::setups(&tool.row()?.timeline, &level.points);
    level.point(&setups[lanes::active(&setups, tool.shown_tick())?].name)
}

/// The commands that put the shot's camera where the view went.
fn moved(app: &App, was: Eye, now: &Camera) -> Vec<Action> {
    let turn = authored::look_at([0.0; 3], now.forward());
    let turn = [turn[0], turn[1], was.turn[2]];
    if let Some((doc, line)) = own(app) {
        let edit = acts::moved(doc, &line, app.cinematics.shown_tick(), now.eye(), turn);
        return edit.map(|e| act(CinematicAction::AuthorDrag(e))).into_iter().collect();
    }
    let Some(index) = point(app) else { return Vec::new() };
    let pick = (app.cinematics.point != Some(index)).then(|| act(CinematicAction::SelectPoint(Some(index))));
    let step = act(CinematicAction::Gesture { index, position: now.eye(), orientation: turn });
    pick.into_iter().chain([step]).collect()
}

/// The name of the shot at the playhead, which one it is, and the time.
fn chip(app: &App) -> Option<(String, String)> {
    let tool = &app.cinematics;
    let tick = tool.shown_tick();
    let time = if tool.view.time == script::TimeDisplay::Seconds {
        format!("{:.2} s", super::secs(tick))
    } else {
        script::time_in(tick, tool.view.time)
    };
    let (name, n, of) = match filmed(app).map(Document::to_timeline) {
        Some(line) => {
            let shot = line::shot_at(&line, tick)?;
            let shots = line::clips(&line, Kind::Camera);
            (sheet::clip_name(shot), shots.iter().position(|c| c.id == shot.id)?, shots.len())
        }
        None => {
            let setups = lanes::setups(&tool.row()?.timeline, &tool.shown_points());
            let n = lanes::active(&setups, tick)?;
            (setups[n].name.clone(), n, setups.len())
        }
    };
    Some((name, format!("{} of {of}   {time}", n + 1)))
}

/// Whether the shown cinematic plays under the game's black bars at `tick`.
fn bars(app: &App, tick: u32) -> bool {
    match own(app) {
        Some((doc, _)) => doc.watching.bars,
        None => app.cinematics.disc.disc().is_some_and(|d| d.bars(tick)),
    }
}

/// What the picture has not got of a level's own cutscene, for the person
/// who looks at it.
fn missing(app: &App) -> Option<String> {
    let disc = &app.cinematics.disc;
    let why = disc.why().or_else(|| disc.disc()?.notes.first().map(String::as_str))?;
    Some(format!("Not all of it is in the picture. {why}"))
}

/// Puts the cast in the picture, as they are at `tick`. The game has its own
/// where it shows the cinematic.
fn people(cx: &mut Cx<'_, '_>, tick: u32) {
    cx.studio.viewport.tools.ghost.light = None;
    let shown = &mut cx.studio.viewport.tools.ghost.people;
    shown.clear();
    if cx.app.cinematics.game_shows() {
        return;
    }
    let picked = cx.app.cinematics.authored.picked;
    let line = own(cx.app).map(|(_, line)| line);
    let selected = line.as_ref().and_then(|line| match picked? {
        Pick::Track(id) => line.main.actor_of(id),
        Pick::Clip(id) => line.main.track_of(id).ok()?.actor.as_deref(),
        _ => None,
    });
    let people = cx.app.cinematic_people(tick);
    if people.reading {
        crate::perf::keep_drawing("cinematic people");
    }
    cx.studio.viewport.tools.ghost.light = people.light.map(ghost::lit);
    shown.extend(people.cast.into_iter().filter_map(|him| {
        let track = line.as_ref().and_then(|line| line.main.tracks.iter()
            .find(|t| t.within.is_none() && t.actor.as_deref() == Some(him.actor.as_str())).map(|t| t.id));
        Some(Person { track, selected: selected == Some(him.actor.as_str()), piece: him.piece?, nodes: him.nodes, sphere: him.sphere })
    }));
}

#[derive(Default)]
pub(super) struct Stage {
    /// The view while it is moved: the document follows it a frame behind.
    held: Option<Camera>,
}

impl Stage {
    /// The view is moving a shot's camera.
    pub(super) fn steers(&self) -> bool {
        self.held.is_some()
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, start: bool) {
        let ui = cx.ui;
        let stage = Area::here(ui, cx.room);
        let ([x, y], foot) = stage.corners();
        if start {
            self.held = None;
            rest(cx.app, &mut cx.studio.viewport.camera);
            cx.studio.viewport.hide_surface();
            cx.studio.viewport.under = None;
            cx.studio.viewport.tools.ghost.people.clear();
            stage.paint(theme::WELL);
            game::chooser(cx);
            landing(cx, [x, y], foot);
            return;
        }
        let [w, h] = stage.size();
        let aspect = w / h.max(1.0);
        let see = cx.app.cinematics.see;
        let tick = cx.app.cinematics.shown_tick();
        let shot = eye(cx.app, tick);
        let through = shot.filter(|_| see == See::Shot).and_then(|eye| Some((eye, self.aim(cx, eye, aspect)?)));
        if through.is_none() {
            self.held = None;
            rest(cx.app, &mut cx.studio.viewport.camera);
        }
        // The corner takes its press before the picture under it does.
        let corner = stage.pad(Pad::all(space::WORD)).stick(Stick::BottomRight, CORNER);
        let small = shot.filter(|_| see == See::Both && w > 2.0 * CORNER[0] && h > 2.0 * CORNER[1]);
        if small.is_some() {
            corner.draw(ui, |area| {
                let tip = Tip::new("The shot", "What the camera sees at this moment. A press looks through it");
                if touch::touch(ui, "##cine-corner", area.size(), &tip).clicked {
                    cx.actions.push(act(CinematicAction::See(See::Shot)));
                }
            });
        }

        stage.draw(ui, |_| {
            cx.app.cinematics.in_shot = through.is_some();
            // The cinematic lights the level: no bar for the time of day.
            cx.studio.viewport.tools.no_daylight = true;
            people(cx, tick);
            game::picture(cx);
            cx.studio.viewport.tools.no_daylight = false;
            cx.app.cinematics.in_shot = false;
        });

        if let Some((eye, aimed)) = through {
            self.steer(cx, eye, &aimed);
            over(ui, cx.app, [x, y, w, h], tick);
        }
        if let Some(eye) = small {
            let ([x, y], _) = corner.corners();
            framing(ui, [x, y, corner.width(), corner.height()], eye.at, eye.turn, eye.lens, &stands(cx.app, tick));
        }
        landing(cx, [x, y], foot);
        let bar = through.is_some() && bars(cx.app, tick);
        let strip = stage.pad(Pad { bottom: space::EDGE + letterbox(h, bar), ..Pad::all(space::EDGE) })
            .stick(Stick::Bottom, [stage.width(), size::CHIP]);
        let halves = strip.columns(&[Len::REST; 2], space::WORD);
        if let Some((name, facts)) = chip(cx.app) {
            let ([left, _], [_, bottom]) = halves[0].corners();
            bar::facts(ui, [left, bottom], halves[0].width(), &name, &facts);
        }
        if through.is_some() {
            let words = match hand(cx.app) {
                Ok(()) => "Looking through the camera. Drag to move it.".to_owned(),
                Err(why) => format!("Looking through the camera. {why}."),
            };
            let words = missing(cx.app).unwrap_or(words);
            let wide = ui.calc_text_size(&words)[0].ceil() + 2.0 * space::WORD;
            let chip = halves[1].stick(Stick::BottomRight, [wide, size::CHIP]);
            let ([left, _], [_, bottom]) = chip.corners();
            bar::facts(ui, [left, bottom], chip.width(), &words, "");
        }
    }

    /// Put the picture behind the shot's camera, keeping the view it had.
    fn aim(&self, cx: &mut Cx<'_, '_>, eye: Eye, aspect: f32) -> Option<Camera> {
        let camera = self.held.or_else(|| camera_of(eye, aspect))?;
        let app = &mut *cx.app;
        FREE.with_borrow_mut(|free| {
            let map = app.session.map_name();
            if free.as_ref().is_none_or(|f| f.map.as_deref() != map) {
                *free = Some(Free { map: map.map(str::to_owned), camera: *app.session.camera() });
            }
        });
        if *app.session.camera() != camera {
            *app.session.camera_mut() = camera;
            // At once: a change from elsewhere is glided to otherwise.
            if self.held.is_none() {
                cx.studio.viewport.camera.reset();
            }
        }
        Some(camera)
    }

    /// The shot's camera goes where the view was moved to. One drag, or one
    /// flight with the keys, is one step of Undo.
    fn steer(&mut self, cx: &mut Cx<'_, '_>, eye: Eye, aimed: &Camera) {
        let now = *cx.app.session.camera();
        if went(aimed, &now) && hand(cx.app).is_ok() {
            self.held = Some(now);
            cx.actions.extend(moved(cx.app, eye, &now));
            crate::perf::keep_drawing("cinematic camera");
            return;
        }
        if self.held.is_some() && at_rest(cx) {
            self.held = None;
            let end = if own(cx.app).is_some() { CinematicAction::AuthorEnd } else { CinematicAction::EndGesture };
            cx.actions.push(act(end));
        }
    }
}

fn letterbox(height: f32, on: bool) -> f32 {
    if on { BAR.min((height * 0.125).round()) } else { 0.0 }
}

/// What the cinematic itself puts over the picture: its fades, titles and
/// lines, the game's black bars, and the guides.
fn over(ui: &Ui, app: &App, [x, y, w, h]: [f32; 4], tick: u32) {
    let dl = theme::paint();
    let (a, b) = ([x, y], [x + w, y + h]);
    let bar_h = letterbox(h, bars(app, tick));
    let centred = |words: &str, foot: f32| {
        let wide = ui.calc_text_size(words)[0].min(w);
        let left = x + ((w - wide) * 0.5).round();
        touch::fill(&dl, [left - space::ICON, foot - size::ROW], [left + wide + space::ICON, foot], t::LABEL_SHADE);
        touch::text(ui, &dl, left, foot - size::ROW, size::ROW, w, [1.0; 4], words);
    };
    ui.with_clip_rect(a, b, true, || {
        let frame = shown(app).and_then(|doc| Player::new(doc).ok()).map(|p| p.at(f64::from(tick)));
        if let Some(frame) = &frame {
            for f in &frame.fades {
                let [r, g, blue] = f.colour.map(|c| c as f32);
                touch::fill_value(&dl, a, b, [r, g, blue, f.amount as f32]);
            }
        }
        if bar_h > 0.0 {
            touch::fill(&dl, a, [b[0], y + bar_h], t::BLACK);
            touch::fill(&dl, [x, b[1] - bar_h], b, t::BLACK);
        }
        // Lines and titles have the picture above its caption chips.
        let mut foot = b[1] - bar_h - space::EDGE - size::CHIP - space::WORD;
        if let Some(frame) = &frame {
            for said in frame.lines.iter().filter(|l| !l.subtitle.is_empty()) {
                centred(&said.subtitle, foot);
                foot -= size::ROW + space::ICON;
            }
            for title in frame.titles.iter().filter(|t| t.opacity > 0.0) {
                // One with no words of its own is the level's by that name.
                let level = app.cinematics.level().and_then(|l| l.title(&title.title)).map(|t| t.text.as_str());
                centred(Some(title.text.as_str()).filter(|t| !t.is_empty()).or(level).unwrap_or(&title.title), foot);
                foot -= size::ROW + space::ICON;
            }
        }
        if app.cinematics.view.guides {
            for k in [1.0, 2.0] {
                let (gx, gy) = ((x + w * k / 3.0).round(), (y + h * k / 3.0).round());
                touch::fill(&dl, [gx, y], [gx + 1.0, b[1]], t::MESH_AROUND);
                touch::fill(&dl, [x, gy], [b[0], gy + 1.0], t::MESH_AROUND);
            }
            for [a, b] in guides([x, y, w, h]) {
                touch::line(&dl, a, b, t::OVER_ANY);
            }
        }
    });
}

/// Something of the window is carried over the picture.
fn landing(cx: &mut Cx<'_, '_>, a: [f32; 2], b: [f32; 2]) {
    if !drag::carrying() {
        return;
    }
    let app = &*cx.app;
    let at = cx.studio.viewport.under.as_ref().and_then(|ray| app.session.surface_hit_visible(ray, &app.layers));
    if let Some(carried) = drag::land(cx.ui, a, b, |carried| drops::judge(app, carried)) {
        let place = at.map_or_else(|| drops::ahead(cx.app), |at| at.map(f64::from));
        let head = cx.app.cinematics.playhead;
        drops::put(cx, &carried, None, head, place);
    }
}

/// The menu of a camera or a mark right clicked in the picture: take it
/// away, or put another where the level is seen from.
pub(crate) fn world_menu(ui: &Ui, app: &mut App, id: &str) {
    let Some(_menu) = menu::here(ui, id) else { return };
    let mut asked = Vec::new();
    let picked = app.cinematics.authored.picked;
    if let Some(shot) = picked.and_then(|p| point_name(app, p))
        && MenuRow::new("cine-world-shot", "A shot from it").does("Puts a shot from this camera at the playhead").show(ui)
    {
        asked.push(change(vec![acts::shot_from(&shot, app.cinematics.playhead)]));
    }
    if MenuRow::new("cine-world-point", "Add a camera here").does("A camera point where the level is seen from now").show(ui) {
        asked.extend(point_here(app));
    }
    if MenuRow::new("cine-world-flag", "Add a mark here").does("A place to walk to or stand at, where the level is seen from now").show(ui) {
        asked.extend(flag_here(app));
    }
    if let Some(gone) = picked.and_then(super::menus::remove) {
        menu::rule(ui);
        if MenuRow::new("cine-world-remove", "Delete").does("Takes it away. A shot from it keeps its place in time").danger().show(ui) {
            asked.push(gone);
        }
    }
    for action in asked {
        app.dispatch(action);
    }
}

/// The name of the camera point that is picked.
fn point_name(app: &App, pick: Pick) -> Option<String> {
    let Pick::Point(i) = pick else { return None };
    Some(own(app)?.0.points.get(i)?.name.clone())
}

fn author(edit: Edit) -> Action {
    act(CinematicAction::Author { name: None, edit })
}

/// A camera point where the level is seen from, in the shown document.
pub(super) fn point_here(app: &App) -> Option<Action> {
    own(app)?;
    let camera = app.session.camera();
    let orientation = authored::look_at([0.0; 3], camera.forward());
    Some(author(Edit::PointAdd { name: None, position: camera.eye(), orientation }))
}

/// A mark under where the level is seen from, facing the same way.
pub(super) fn flag_here(app: &App) -> Option<Action> {
    own(app)?;
    let turn = authored::look_at([0.0; 3], app.session.camera().forward());
    Some(author(Edit::FlagAdd { name: None, position: drops::ahead(app).map(|v| v as f32), facing: [turn[0], 0.0] }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guides_sit_inside_the_picture() {
        let [action, title] = guides([100.0, 50.0, 1600.0, 900.0]);
        let near = |got: [[f32; 2]; 2], want: [[f32; 2]; 2]| got.iter().flatten().zip(want.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-3);
        assert!(near(action, [[180.0, 95.0], [1620.0, 905.0]]), "{action:?}");
        assert!(near(title, [[260.0, 140.0], [1540.0, 860.0]]), "{title:?}");
    }

    #[test]
    fn a_view_that_only_changes_its_lens_has_not_moved() {
        let eye = Eye { at: [1.0, 2.0, 3.0], turn: [0.4, -0.2, 0.0], lens: 70.0 };
        let camera = camera_of(eye, 16.0 / 9.0).unwrap();
        let other = camera_of(Eye { lens: 30.0, ..eye }, 16.0 / 9.0).unwrap();
        assert!(camera.fov_y > other.fov_y, "{} is not wider than {}", camera.fov_y, other.fov_y);
        assert!(!went(&camera, &other));
        assert!(went(&camera, &camera_of(Eye { at: [1.0, 2.0, 3.1], ..eye }, 16.0 / 9.0).unwrap()));
        assert!(went(&camera, &camera_of(Eye { turn: [0.5, -0.2, 0.0], ..eye }, 16.0 / 9.0).unwrap()));
    }
}
