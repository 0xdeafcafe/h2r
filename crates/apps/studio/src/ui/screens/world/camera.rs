//! Camera (docs/apps/studio/design/world.md, "Camera"): the cameras the
//! level has of its own, for its opening shot and its picture. One is picked
//! in the list or on the picture, moved there with the arrows and the ring,
//! or flown: looked through, the view is the camera, and moving the one
//! moves the other. Which cameras are the level's own is
//! `app::world_cameras`'s, what is drawn and pressed is
//! `viewport::camera_tool`'s.

use content::map_list::{PREVIEW_H, PREVIEW_W};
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
use crate::ui::kit::field::{Combo, Number, Shown, Vector};
use crate::ui::kit::form::{band, band_with};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::Area;
use crate::ui::screens::cinematic::{at_rest, went};
use crate::ui::shell::{Cell, Cx, Pane, Place, Status};
use crate::viewport::GizmoOp;

const PANE: &str = "cameras";
const PICK: &str = "Pick a camera first";
const SELECT: (&str, &str) = ("Return to Select", "Go back to selecting things in the level");
const THROUGH: &str = "Stop looking through the camera first";
const HERE_WORDS: &str = "Put it where I look from";
const HERE_DOES: &str = "Moves the picked camera to where the level is seen from now";
const PICTURE_WORDS: &str = "Take the level's picture";
const PICTURE_DOES: &str = "Looks through this camera and frames the picture shown in the map list";
const MOVES: &str = "The camera moves as you fly or drag with the middle button";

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
    lens_open: bool,
    picture_open: bool,
    details: super::level_picture::LevelPicture,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            known: LevelCameras::default(),
            free: None,
            aimed: None,
            held: None,
            list_open: true,
            picked_open: true,
            lens_open: true,
            picture_open: true,
            details: super::level_picture::LevelPicture::folded(),
        }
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
        let count = self.known.own.len().to_string();
        band_with(ui, "cameras-own", "Level cameras", &count, &mut self.list_open, 0.0, || {});
        if !self.list_open {
            return;
        }
        for camera in &self.known.own {
            let index = camera.index;
            let id = format!("camera-{index}");
            let does = "Double-click or press Enter to look through this camera. Right-click or press the menu key for actions";
            let picked = cx.app.cinematics.point == Some(index);
            let note = if camera.opens {
                "Opens here"
            } else if picked && cx.app.world.through {
                "Looking through"
            } else {
                ""
            };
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
            land::say(ui, Level::Info, "Choose a camera in the list or in the picture");
            return;
        };
        let name = Tip::new("Name", "What the map calls it: a script finds it by this");
        land::property(ui, "camera-name", name, None, |w| {
            Shown { ink: crate::ui::kit::tokens::TEXT, ..Shown::new("camera-name", name, &point.name, w) }.show(ui);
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
        let through = cx.app.world.through;
        let (words, does) = look_words(through);
        let [look, move_here] = super::level_picture::camera_actions(ui, [
            Button::new("camera-look", words, does),
            Button::new("camera-here", HERE_WORDS, HERE_DOES).off(through.then_some(THROUGH)),
        ]);
        if look {
            cx.app.look_through_camera(!through);
        }
        if move_here {
            here(cx, index);
        }
    }

    fn lens(&mut self, cx: &mut Cx<'_, '_>) {
        use crate::camera::{DEFAULT_FOV, MAX_FOV, MIN_FOV};

        let ui = cx.ui;
        band_with(ui, "camera-lens-section", "Lens", "Preview only", &mut self.lens_open, 0.0, || {});
        if !self.lens_open {
            return;
        }
        let tip = Tip::new("Field of view", "Field of view in degrees across a 4:3 view")
            .key(Bound::Own("Enter"));
        let mut fov = cx.app.camera_fov();
        if land::number(ui, "camera-lens", tip, DEFAULT_FOV, &mut fov, |field| {
            field.ends([MIN_FOV, MAX_FOV]).step(0.5, 1).usual(DEFAULT_FOV).unit("°")
        }) {
            cx.actions.push(Action::SetCameraFov(fov));
        }
        if cx.app.map_picture.framing() {
            let tip = Tip::new("Guides", "Divide the frame into thirds to help compose the picture");
            land::property(ui, "camera-guides", tip, None, |w| {
                let choices = ["Thirds", "None"];
                let on = usize::from(cx.app.map_picture.hide_thirds);
                if let Some(n) = Combo::new("camera-guides-value", tip, choices[on], w).icon(Icon::Grid).choose(ui, &choices, on) {
                    cx.app.map_picture.hide_thirds = n == 1;
                }
            });
        }
    }

    fn picture(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        band(ui, "camera-picture-section", "Level picture", "", &mut self.picture_open);
        if !self.picture_open {
            return;
        }
        if cx.app.map_picture.framing() {
            super::level_picture::framing_controls(cx, None, "camera-picture");
        } else {
            land::acts(ui, |w| {
                if Button::new("camera-picture", PICTURE_WORDS, PICTURE_DOES).icon(Icon::Picture)
                    .width(w).off(cx.app.picture_off()).show(ui)
                {
                    frame_picture(cx);
                }
            });
        }
    }
}

fn look_words(through: bool) -> (&'static str, &'static str) {
    if through {
        ("Leave camera", "Returns to the free camera")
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

fn select(cx: &mut Cx<'_, '_>) {
    if let Err(why) = cx.app.take_world_tool(WorldTool::Select) {
        cx.app.info(why);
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
        let choices = [("Free cam", "Returns to the free camera"), ("Look through it", MOVES)];
        let view = bar::centred(ui, size::field(), || {
            crate::ui::kit::tabs::named_choices(ui, "camera-mode", &["camera-free", "camera-through"],
                &choices, &[None, none], usize::from(through && none.is_none()), None)
        });
        if let Some(n) = view {
            cx.app.look_through_camera(n == 1);
        }
        bar::next(ui);
        let list = &self.known.own;
        let names = list.iter().map(|camera| camera.name.as_str()).collect::<Vec<_>>();
        let current = list.iter().position(|camera| Some(camera.index) == cx.app.cinematics.point);
        let name = current.map_or("Camera", |i| names[i]);
        let tip = Tip::new("Camera", "Chooses one of the level's cameras");
        if let Some(n) = Combo::new("camera-choose", tip, name, size::FACT_LABEL[1] + space::WORD).icon(Icon::Camera).bar()
            .off(names.is_empty().then_some("The level has no cameras")).choose(ui, &names, current.unwrap_or(usize::MAX))
            && let Err(why) = cx.app.pick_level_camera(list[n].index, through)
        {
            cx.app.info(why);
        }
        bar::gap(ui);
        bar::word(ui, "Lens");
        let mut fov = cx.app.camera_fov();
        let tip = Tip::new("Lens", "Field of view in degrees across a 4:3 view");
        if bar::centred(ui, size::FIELD, || {
            Number::new("camera-bar-lens", tip, size::DIALOG_BUTTON[0]).ends([crate::camera::MIN_FOV, crate::camera::MAX_FOV])
                .step(0.5, 1).unit("°").show(ui, &mut fov)
        }) {
            cx.actions.push(Action::SetCameraFov(fov));
        }
        bar::gap(ui);
        let framing = cx.app.map_picture.framing();
        let off = if framing { None } else { none.or_else(|| cx.app.picture_off()) };
        if Tool::new("camera-frame", Icon::Picture, "Level picture", PICTURE_DOES).switch(framing).off(off).show(ui) {
            if framing {
                if let Err(why) = cx.app.frame_picture(false) {
                    cx.app.info(why);
                }
            } else {
                frame_picture(cx);
            }
        }
        bar::next(ui);
        let off = (!cx.app.map_picture.framing()).then_some("Frame the level picture first");
        if Tool::new("camera-thirds", Icon::Grid, "Guides", "Show thirds over the level picture")
            .switch(off.is_none() && !cx.app.map_picture.hide_thirds).off(off).show(ui)
        {
            cx.app.map_picture.hide_thirds = !cx.app.map_picture.hide_thirds;
        }
        if through {
            return;
        }
        bar::next(ui);
        let off = none;
        let op = &mut cx.studio.viewport.op;
        if Tool::new("camera-move", Icon::Move, "Move", "Shows arrows on the picked camera").on(*op == GizmoOp::Translate).off(off).show(ui) {
            *op = GizmoOp::Translate;
        }
        bar::next(ui);
        if Tool::new("camera-rotate", Icon::Rotate, "Turn", "Shows a ring round the picked camera").on(*op == GizmoOp::Rotate).off(off).show(ui) {
            *op = GizmoOp::Rotate;
        }
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new(PANE, "Cameras", Icon::Camera, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        if let Some(why) = &self.known.unread {
            if feedback::empty(ui, "cameras-unread", Icon::Warning, "Could not read the level cameras", why, Some(SELECT), room) {
                select(cx);
            }
            return;
        }
        if self.known.own.is_empty() {
            let (id, mut hint, action) = if self.known.cinematic > 0 {
                ("cameras-cinematic", cinematic_count(self.known.cinematic), ("Open Cinematics", "Open the level's shot cameras"))
            } else {
                ("cameras-none", String::new(), SELECT)
            };
            if let Some(why) = self.known.unsure {
                if !hint.is_empty() {
                    hint.push('\n');
                }
                hint.push_str(why);
            }
            if feedback::empty(ui, id, Icon::Camera, "No level cameras", &hint, Some(action), room) {
                if self.known.cinematic > 0 {
                    cinematics(cx);
                } else {
                    select(cx);
                }
            }
            return;
        }
        Area::here(ui, room).scroll(ui, "##level-cameras", |col| {
            if let Some(why) = self.known.unsure {
                col.put(|_| land::say(ui, Level::Warning, why));
            }
            col.put(|_| self.list(cx));
            col.put(|_| self.picked(cx));
            if cx.app.level_camera().is_some() {
                col.put(|_| self.lens(cx));
                col.put(|_| self.picture(cx));
                col.put(|_| self.details.details(cx, None));
            }
        });
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let (_, point) = app.level_camera()?;
        if app.map_picture.framing() {
            return Some((format!("Looking through {}", point.name), "Esc leaves the frame".to_owned()));
        }
        if app.world.through {
            return Some((format!("Looking through {}", point.name), "Esc leaves the camera".to_owned()));
        }
        Some((point.name.clone(), format!("{:.0}\u{b0}", app.camera_fov())))
    }

    fn status(&self, app: &App) -> Status {
        let hint = if app.world.through {
            "Hold the right button and fly to move the camera. Esc leaves it."
        } else if app.level_camera().is_some() {
            "Drag an arrow to move the camera. Choose Turn for rotation."
        } else {
            ""
        };
        let mut status = Status { hint: hint.to_owned(), cells: Vec::new() };
        if app.map_picture.framing() {
            status.cells.push(Cell {
                id: "camera-frame-size",
                words: format!("{PREVIEW_W} × {PREVIEW_H}"),
                does: "Size of the level picture in pixels",
                acts: false,
            });
        }
        status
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
        let framed = through && cx.studio.viewport.framing.is_some();
        let seen = cx.app.level_camera().filter(|_| framed)
            .map(|(_, point)| format!("{}  {:.0}\u{b0}", point.name, cx.app.camera_fov()));
        let input = &mut cx.studio.viewport.tools.camera;
        (input.on, input.through, input.seen) = (true, through, seen);
        input.own.clear();
        input.own.extend(self.known.own.iter().map(|c| c.index));
    }

    fn drawn(&mut self, cx: &mut Cx<'_, '_>) {
        // Another page's picture of the level has none of it.
        let input = &mut cx.studio.viewport.tools.camera;
        (input.on, input.through, input.seen) = (false, false, None);
        cx.app.cinematics.in_shot = false;
        if let Some((index, aimed)) = self.aimed.take() {
            self.steer(cx, index, &aimed);
        }
    }
}

#[cfg(test)]
mod tests;
