//! Camera (docs/apps/studio/design/world.md, "Camera"): the cameras the
//! level has of its own, for its opening shot and its picture. One is picked
//! in the list or on the picture, moved there with the arrows and the ring,
//! or flown: looked through, the view is the camera, and moving the one
//! moves the other. Which cameras are the level's own is
//! `app::world_cameras`'s, what is drawn and pressed is
//! `viewport::camera_tool`'s.

use dear_imgui_rs::MouseButton;
use scenario_edit::geometry::{Camera as View, Vec3};

use super::hand::Hand;
use super::land;
use crate::app::cinematics::{authored, camera_at};
use crate::app::world_cameras::LevelCameras;
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App, CinematicAction};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Shown, Vector};
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;
use crate::ui::screens::cinematic::{at_rest, went};
use crate::ui::shell::{Cell, Cx, Pane, Place, Status};
use crate::viewport::GizmoOp;

const PANE: &str = "cameras";
const PICK: &str = "Pick a camera first";
const THROUGH: &str = "Stop looking through the camera first";
const HERE_WORDS: &str = "Put it where I look from";
const HERE_DOES: &str = "Moves the picked camera to where the level is seen from now";
const PICTURE_WORDS: &str = "Take the level's picture";
const PICTURE_DOES: &str = "Looks through this camera and frames the picture shown in the map list";
const MOVES: &str = "The view and the camera move as one: fly, or drag with the middle button. Every move is one step of Undo";

pub(super) struct Camera {
    /// The level's cameras, as the last frame found them.
    known: LevelCameras,
    /// The view of the level from before it was looked through one, and the
    /// map it is of.
    free: Option<(Option<String>, View)>,
    /// The view this frame's picture was given: the picked camera's.
    aimed: Option<(usize, View)>,
    /// The view while it is moved: the camera follows it a frame behind.
    held: Option<(usize, View)>,
    list_open: bool,
    picked_open: bool,
}

impl Default for Camera {
    fn default() -> Self {
        Self { known: LevelCameras::default(), free: None, aimed: None, held: None, list_open: true, picked_open: true }
    }
}

fn act(action: CinematicAction) -> Action {
    Action::Cinematic(action)
}

/// What turns a camera the way `view` looks, leaning over as it did.
fn turned(view: &View, roll: f32) -> Vec3 {
    let turn = authored::look_at([0.0; 3], view.forward());
    [turn[0], turn[1], roll]
}

fn count(n: usize) -> String {
    format!("{n} camera{}", if n == 1 { "" } else { "s" })
}

impl Camera {
    /// Give the level the view it had before it was looked through a camera.
    fn back(&mut self, cx: &mut Cx<'_, '_>) {
        self.held = None;
        if let Some((map, view)) = self.free.take()
            && map.as_deref() == cx.app.session.map_name()
        {
            let fov_y = cx.app.session.camera().fov_y;
            *cx.app.session.camera_mut() = View { fov_y, ..view };
            cx.studio.viewport.camera.reset();
        }
    }

    /// Put the picture behind the picked camera, keeping the view it had.
    fn aim(&mut self, cx: &mut Cx<'_, '_>) -> Option<(usize, View)> {
        let (index, point) = cx.app.level_camera().filter(|_| cx.app.world.through)?;
        let now = *cx.app.session.camera();
        let map = cx.app.session.map_name().map(str::to_owned);
        if self.free.as_ref().is_none_or(|(of, _)| *of != map) {
            self.free = Some((map, now));
            self.held = None;
        }
        self.held = self.held.filter(|(held, _)| *held == index);
        let pose = match self.held {
            Some((_, view)) => view,
            None => camera_at(point.position, point.orientation)?,
        };
        // The World's preview lens applies even while the pose is held.
        let view = View { fov_y: now.fov_y, ..pose };
        if now != view {
            *cx.app.session.camera_mut() = view;
            // At once: a change from elsewhere is glided to otherwise.
            if self.held.is_none() {
                cx.studio.viewport.camera.reset();
            }
        }
        Some((index, view))
    }

    /// The camera goes where the view was moved to. One drag, or one flight
    /// with the keys, is one step of Undo.
    fn steer(&mut self, cx: &mut Cx<'_, '_>, index: usize, aimed: &View) {
        let now = *cx.app.session.camera();
        let Some((_, point)) = cx.app.level_camera().filter(|(picked, _)| *picked == index && cx.app.world.through) else { return };
        if went(aimed, &now) {
            self.held = Some((index, now));
            let orientation = turned(&now, point.orientation[2]);
            cx.actions.push(act(CinematicAction::Gesture { index, position: now.eye(), orientation }));
            crate::perf::keep_drawing("level camera");
        } else if self.held.is_some() && at_rest(cx) {
            self.held = None;
            cx.actions.push(act(CinematicAction::EndGesture));
        }
    }

    fn list(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        band(ui, "cameras-own", "The level's cameras", &self.known.own.len().to_string(), &mut self.list_open);
        if !self.list_open {
            return;
        }
        for camera in &self.known.own {
            let index = camera.index;
            let id = format!("camera-{index}");
            let does = "Double-click or press Enter to look through this camera. Right-click or press the menu key for actions";
            let note = if camera.opens { "Opens here" } else { "" };
            let picked = cx.app.cinematics.point == Some(index);
            let hit = Row::new(&id, &camera.name).list().icon(Icon::Camera).note(note)
                .selected(picked, cx.focused).does(does).show(ui);
            let asks_menu = hit.at.asks_menu(ui);
            if !picked && (hit.clicked || hit.opened || asks_menu) {
                cx.app.dispatch(act(CinematicAction::SelectPoint(Some(index))));
            }
            if hit.opened {
                cx.app.look_through_camera(true);
            }
            if let Some(_menu) = menu::context_at(ui, &id, hit.at.rect(), asks_menu) {
                camera_menu(cx, index);
            }
        }
        if self.known.cinematic > 0 {
            let words = cinematic_count(self.known.cinematic);
            let does = "Open Cinematics to work with the cameras used by its shots";
            let hit = Row::new("cameras-cinematic", &words).list().icon(Icon::Film).dim(true).does(does).show(ui);
            if hit.clicked || hit.opened {
                cinematics(cx);
            }
        }
    }

    fn picked(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        band(ui, "camera-picked", "Camera", "", &mut self.picked_open);
        if !self.picked_open {
            return;
        }
        let Some((index, point)) = cx.app.level_camera().map(|(i, p)| (i, p.clone())) else {
            land::say(ui, Level::Info, "Pick a camera above, or click one in the picture");
            return;
        };
        let name = Tip::new("Name", "What the map calls it: a script finds it by this");
        land::property(ui, "camera-name", name, None, |w| {
            Shown::new("camera-name", name, &point.name, w).show(ui);
        });
        let mut position = point.position;
        let mut degrees = point.orientation.map(f32::to_degrees);
        let mut changed = false;
        let tip = Tip::new("Stands at", "Where it is in the level");
        land::property(ui, "camera-at", tip, None, |width| {
            let field = Vector { id: "camera-at", tip, width, speed: 0.02, decimals: 2, unit: "", steers: false, change: Default::default(), off: None };
            changed |= field.show(ui, &mut position).changed;
        });
        let mut turned_to = false;
        let tip = Tip::new("Turned", "Round, up or down, and over to a side");
        land::property(ui, "camera-turn", tip, None, |width| {
            let field = Vector { id: "camera-turn", tip, width, speed: 0.5, decimals: 1, unit: "\u{b0}", steers: false, change: Default::default(), off: None };
            turned_to = field.show(ui, &mut degrees).changed;
        });
        if (changed || turned_to) && position.iter().chain(&degrees).all(|v| v.is_finite()) {
            // What was not changed keeps its bits.
            let orientation = if turned_to { degrees.map(f32::to_radians) } else { point.orientation };
            cx.actions.push(act(CinematicAction::Gesture { index, position, orientation }));
        }
        land::acts(ui, |w| {
            let through = cx.app.world.through;
            let (words, does) = look_words(through);
            if Button::new("camera-look", words, does).icon(Icon::Show).width(w).show(ui) {
                cx.app.look_through_camera(!through);
            }
        });
        lens(cx);
        land::acts(ui, |w| {
            if Button::new("camera-here", HERE_WORDS, HERE_DOES).icon(Icon::Target).width(w)
                .off(cx.app.world.through.then_some(THROUGH)).show(ui)
            {
                here(cx, index);
            }
        });
        if cx.app.map_picture.framing() {
            super::level_picture::framing_controls(cx, None, "camera-picture");
            return;
        }
        land::acts(ui, |w| {
            if Button::new("camera-picture", PICTURE_WORDS, PICTURE_DOES).icon(Icon::Picture)
                .width(w).off(cx.app.picture_off()).show(ui)
            {
                frame_picture(cx);
            }
        });
    }
}

fn lens(cx: &mut Cx<'_, '_>) {
    use crate::camera::{DEFAULT_FOV, MAX_FOV, MIN_FOV};

    let tip = Tip::new("Lens (Preview only)", "Field of view in degrees across a 4:3 view. The level camera stores its name, position and turn")
        .key(Bound::Own("Enter"));
    let mut fov = cx.app.camera_fov();
    if land::number(cx.ui, "camera-lens", tip, DEFAULT_FOV, &mut fov, |field| {
        field.ends([MIN_FOV, MAX_FOV]).step(0.5, 1).usual(DEFAULT_FOV).unit("°")
    }) {
        cx.actions.push(Action::SetCameraFov(fov));
    }
}

fn look_words(through: bool) -> (&'static str, &'static str) {
    if through {
        ("Stop looking through it", "Gives the level back the view it had")
    } else {
        ("Look through it", MOVES)
    }
}

fn cinematic_count(n: usize) -> String {
    format!("{n} in Cinematics")
}

fn camera_menu(cx: &mut Cx<'_, '_>, index: usize) {
    let ui = cx.ui;
    let picked = cx.app.cinematics.point == Some(index);
    let through = cx.app.world.through;
    let off = (!picked).then_some(PICK);
    let (words, does) = look_words(through);
    if MenuRow::new("camera-look", words).does(does).icon(Icon::Show).off(off).show(ui) {
        cx.app.look_through_camera(!through);
    }
    if MenuRow::new("camera-here", HERE_WORDS).does(HERE_DOES).icon(Icon::Target)
        .off(off.or(cx.app.world.through.then_some(THROUGH))).show(ui)
    {
        here(cx, index);
    }
    let framing = cx.app.map_picture.framing().then_some("The frame is already open");
    if MenuRow::new("camera-picture", PICTURE_WORDS).does(PICTURE_DOES).icon(Icon::Picture)
        .off(off.or(framing).or_else(|| cx.app.picture_off())).show(ui)
    {
        frame_picture(cx);
    }
}

/// Frame from the Camera pane without bringing the Level Picture pane forward.
fn frame_picture(cx: &mut Cx<'_, '_>) {
    match cx.app.frame_picture(true) {
        Ok(()) => cx.app.look_through_camera(true),
        Err(why) => cx.app.info(why),
    }
}

/// The page that has the cinematics' cameras.
fn cinematics(cx: &mut Cx<'_, '_>) {
    if let Err(why) = cx.app.open_page("cinematics") {
        cx.app.info(why);
    }
}

/// Camera `index` goes to where the level is seen from.
fn here(cx: &mut Cx<'_, '_>, index: usize) {
    if cx.app.world.through {
        return;
    }
    let view = cx.app.session.camera();
    let (position, orientation) = (view.eye(), turned(view, 0.0));
    cx.actions.push(act(CinematicAction::PointSet { index, position: Some(position), orientation: Some(orientation) }));
}

impl Hand for Camera {
    fn tool(&self) -> WorldTool {
        WorldTool::Camera
    }

    fn icon(&self) -> Icon {
        Icon::Camera
    }

    fn name(&self) -> &'static str {
        "Camera"
    }

    fn does(&self) -> &'static str {
        "Looks through the cameras the level has of its own, and moves them"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let none = cx.app.level_camera().is_none().then_some(PICK);
        let through = cx.app.world.through;
        let off = none.or(through.then_some(THROUGH));
        let op = &mut cx.studio.viewport.op;
        if Tool::new("camera-move", Icon::Move, "Move", "Shows arrows on the picked camera").on(*op == GizmoOp::Translate).off(off).show(ui) {
            *op = GizmoOp::Translate;
        }
        bar::next(ui);
        if Tool::new("camera-rotate", Icon::Rotate, "Turn", "Shows a ring round the picked camera").on(*op == GizmoOp::Rotate).off(off).show(ui) {
            *op = GizmoOp::Rotate;
        }
        bar::gap(ui);
        if Tool::new("camera-through", Icon::Show, "Look through it", MOVES).switch(through).off(none).show(ui) {
            cx.app.look_through_camera(!through);
        }
        bar::next(ui);
        if Tool::new("camera-to-view", Icon::Target, HERE_WORDS, HERE_DOES).off(off).show(ui)
            && let Some((index, _)) = cx.app.level_camera()
        {
            here(cx, index);
        }
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new(PANE, "Cameras", Icon::Camera, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        if let Some(why) = &self.known.unread {
            feedback::empty(ui, "cameras-unread", Icon::Warning, "The level's cameras could not be read", why, None, room);
            return;
        }
        if self.known.own.is_empty() {
            let (mut hint, page) = match self.known.cinematic {
                0 => (String::new(), None),
                n => (cinematic_count(n), Some(("Open Cinematics", "Open the cameras used in the level's cinematics"))),
            };
            if let Some(why) = self.known.unsure {
                if !hint.is_empty() {
                    hint.push('\n');
                }
                hint.push_str(why);
            }
            if feedback::empty(ui, "cameras-none", Icon::Camera, "The level has no camera of its own", &hint, page, room) {
                cinematics(cx);
            }
            return;
        }
        scroll(ui, "##level-cameras", room, || {
            if let Some(why) = self.known.unsure {
                land::say(ui, Level::Warning, why);
            }
            self.list(cx);
            self.picked(cx);
        });
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let (index, point) = app.level_camera()?;
        let name = self.known.own.iter().find(|c| c.index == index)?.name.clone();
        let [x, y, z] = point.position;
        let at = format!("at {x:.1}, {y:.1}, {z:.1}");
        Some((name, if app.world.through { format!("you look through it, {at}") } else { at }))
    }

    fn status(&self, app: &App) -> Status {
        let hint = if self.known.unread.is_some() {
            "The level's cameras are unavailable."
        } else if self.known.own.is_empty() {
            "This level has no camera of its own."
        } else if app.world.through {
            "Hold the right button and fly to move the camera. Esc stops looking through it."
        } else if app.level_camera().is_some() {
            "Drag the arrows to move it, or look through it and fly. Esc lets go of it."
        } else {
            "Click a camera, or pick one at the right."
        };
        let mut cells = Vec::new();
        if self.known.unread.is_none() {
            let does = "How many cameras the level has of its own";
            cells.push(Cell { id: "camera-count", words: count(self.known.own.len()), does, acts: false });
        }
        if self.known.cinematic > 0 {
            let words = format!("{} in cinematics", self.known.cinematic);
            cells.push(Cell { id: "camera-cinematics", words, does: "The cameras its cinematics are shot from. Opens Cinematics, which has them", acts: true });
        }
        Status { hint: hint.to_owned(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "camera-cinematics" {
            cinematics(cx);
        }
    }

    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
        cx.studio.viewport.op = GizmoOp::Translate;
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        self.back(cx);
        cx.app.look_through_camera(false);
        cx.studio.viewport.op = GizmoOp::Translate;
        // It ends what is being moved, too.
        cx.actions.push(act(CinematicAction::SelectPoint(None)));
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        self.known = cx.app.follow_level_cameras();
        self.aimed = self.aim(cx);
        if self.aimed.is_none() {
            self.back(cx);
        }
        // A number dragged in the pane is one step until it is let go. The
        // frame of letting go still has its last value.
        let ui = cx.ui;
        let dragged = ui.is_mouse_down(MouseButton::Left) || ui.is_mouse_released(MouseButton::Left);
        if cx.app.cinematics.in_gesture() && self.held.is_none() && !dragged {
            cx.actions.push(act(CinematicAction::EndGesture));
        }
        let through = self.aimed.is_some();
        cx.app.cinematics.in_shot = through;
        let input = &mut cx.studio.viewport.tools.camera;
        (input.on, input.through) = (true, through);
        input.own.clear();
        input.own.extend(self.known.own.iter().map(|c| c.index));
    }

    fn drawn(&mut self, cx: &mut Cx<'_, '_>) {
        // Another page's picture of the level has none of it.
        let input = &mut cx.studio.viewport.tools.camera;
        (input.on, input.through) = (false, false);
        cx.app.cinematics.in_shot = false;
        if let Some((index, aimed)) = self.aimed.take() {
            self.steer(cx, index, &aimed);
        }
    }
}

#[cfg(test)]
mod tests;
