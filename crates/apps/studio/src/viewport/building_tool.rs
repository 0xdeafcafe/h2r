//! The Building tool on the picture (docs/apps/studio/building-tool.md, "On
//! the picture"): the lines of the building in hand where it would stand, a
//! press that puts it down, and an arrow at each handle. An arrow is dragged
//! to add bays and storeys or to take them away, and pressed for what else
//! fits there. While an opening or stairs are being added a press on a wall
//! says where. What a drag asks for is done by the tool's hand
//! (`ui::screens::world::building`).

use std::sync::Arc;

use building_chunks::{Handle, Puts, hit};
use dear_imgui_rs::Ui;
use scenario_edit::geometry::{Camera, Ray, Vec3};
use structure_pack::Stand;

use super::desk::Desk;
use super::stage::Stage;
use super::terrain_tool::{head, off};
use super::tools::{Pointer, Press};
use super::world_marks::{MARK_WIDTH, Marks};
use super::{ViewportView, snap_to_grid};
use crate::app::building::rooms::Picked;
use crate::app::building::{BuildingTool, InHand, pulled};
use crate::app::rays::axis_param;
use crate::app::world_tool::BuildingView;
use crate::camera::frame_sphere;
use crate::theme;
use crate::ui::kit::{layout::Area, tokens::{self as t, size, space}};

pub(super) mod rooms;

const LINES: [f32; 4] = [0.62, 0.84, 1.0, 0.85];
const WRONG: [f32; 4] = theme::WARN;
const FOOT: [f32; 4] = [1.0, 0.62, 0.20, 0.9];
const ARROW: [f32; 4] = theme::MARK_GREEN;
const HOT: [f32; 4] = theme::MARK_YELLOW;
/// How near an arrow the pointer is to take it, pixels.
const REACH: f32 = 9.0;
/// Bays or storeys one drag adds or takes away, at most.
const NOTCHES: i32 = 12;
/// A move shorter than this is none, in units.
const STILL: f32 = 0.01;
/// Where on the picture one stands that no pointer has been on yet: the
/// ground before the eye, a little under the middle.
const BEFORE_THE_EYE: [f32; 2] = [0.5, 0.62];
/// How far over the ground its foot is drawn, so it does not cut it.
const OVER: f32 = 0.06;

#[derive(Default)]
pub(crate) struct BuildingInput {
    /// The tool is in hand: its hand says so.
    pub(crate) on: bool,
    /// What a press or a drag asked for, for the hand to do.
    pub(crate) asked: Option<Asked>,
    drag: Option<Drag>,
    /// The handle under the pointer.
    hot: Option<String>,
    /// The part whose row in the pane is under the pointer: it is marked.
    pub(crate) marked: Option<String>,
    /// How a building of single pieces is looked at, and which floor: the
    /// edges of what is hidden are too.
    pub(crate) view: BuildingView,
    pub(crate) floor: usize,
    /// The open edge under the pointer.
    hot_edge: Option<building_rooms::EdgeKey>,
    /// The pointer is over a building of single pieces.
    is_over: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Asked {
    /// Pull this handle by so many notches.
    Pull(String, i32),
    /// Look for what else fits at it.
    Fits(String),
    /// Make this storey so high, in units.
    Height(String, f32),
    /// Take this opening or these stairs away.
    Close(String),
    /// Look for what goes in the wall there, with the building's middle over
    /// 0,0 and its front to +x.
    Adds(Puts, Vec3),
    /// Pick this edge or piece of a building of single pieces.
    Pick(Picked),
}

/// A press that is still down.
enum Drag {
    /// The whole building: `by` is from the pointer to its middle, and `was`
    /// where it was before.
    Whole { by: [f32; 2], was: Option<Stand> },
    /// A handle: how far along it the press was, and the notches it is
    /// pulled by.
    Handle { id: String, from: f32, times: i32 },
    /// A single piece that is pressed: where on the picture, from the
    /// pointer to the building's middle, and which piece.
    Held { from: [f32; 2], by: [f32; 2], piece: u32 },
}

/// Where a handle is in the level, and which way it is pulled.
fn grip(hand: &InHand, at: &Stand, handle: &Handle) -> [Vec3; 2] {
    let (foot, out) = hand.grip(handle);
    [at.point(foot), at.vector(out)]
}

fn along(p: Vec3, way: Vec3, by: f32) -> Vec3 {
    std::array::from_fn(|k| p[k] + way[k] * by)
}

/// How long the arrows of a building are.
fn long(hand: &InHand) -> f32 {
    let size = hand.held.judged.size;
    (size[0].max(size[1]).max(size[2]) * 0.12).clamp(1.0, 4.0)
}

/// The notches a drag `by` units outwards is, of those that can be had.
fn notches(by: f32, handle: &Handle) -> i32 {
    if handle.notch <= 0.0 {
        return 0;
    }
    let least = if handle.drops { -NOTCHES } else { 0 };
    let most = if handle.adds { NOTCHES } else { 0 };
    ((by / handle.notch).round() as i32).clamp(least, most)
}

/// The building in hand and where its ghost is, while it can be worked on.
fn shown(tool: &BuildingTool) -> Option<(&Arc<InHand>, Stand)> {
    tool.hand().zip(tool.ghost())
}

/// The handle whose arrow is under `here`, in pixels.
fn under<'a>(hand: &'a InHand, at: &Stand, pointer: &Pointer, size: [f32; 2]) -> Option<&'a Handle> {
    let here = [pointer.uv[0] * size[0], pointer.uv[1] * size[1]];
    let place = |p: Vec3| pointer.camera.project(p, pointer.aspect).map(|s| [s[0] * size[0], s[1] * size[1]]);
    let far = |handle: &Handle| {
        let [foot, out] = grip(hand, at, handle);
        Some(off(here, place(foot)?, place(along(foot, out, long(hand)))?))
    };
    let near = hand.handles.iter().filter_map(|h| Some((far(h).filter(|d| *d <= REACH)?, h)));
    near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, h)| h)
}

/// Where `ray` begins and goes in the space of what stands at `at`.
fn seen_from(at: &Stand, ray: &Ray) -> [Vec3; 2] {
    let back = Stand { at: [0.0; 3], turn: -at.turn };
    [back.vector(std::array::from_fn(|k| ray.origin[k] - at.at[k])), back.vector(ray.dir)]
}

/// Where `ray` meets the building itself, its middle over 0,0 and its front
/// to +x.
fn on_wall(hand: &InHand, at: &Stand, ray: &Ray) -> Option<Vec3> {
    let [from, dir] = seen_from(at, ray);
    let (there, _) = hit(&hand.held.mass, hand.frame.own(from), hand.frame.own_vector(dir))?;
    Some(hand.frame.point(there))
}

/// Whether `ray` meets the box round the building as it stands.
fn meets(hand: &InHand, at: &Stand, ray: &Ray) -> bool {
    let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in hand.lines.iter().flatten() {
        for k in 0..3 {
            (low[k], high[k]) = (low[k].min(p[k]), high[k].max(p[k]));
        }
    }
    let [from, dir] = seen_from(at, ray);
    let (mut near, mut far) = (0.0_f32, f32::MAX);
    for k in 0..3 {
        if dir[k].abs() < 1e-9 {
            if from[k] < low[k] || from[k] > high[k] {
                return false;
            }
            continue;
        }
        let ends = [(low[k] - from[k]) / dir[k], (high[k] - from[k]) / dir[k]];
        near = near.max(ends[0].min(ends[1]));
        far = far.min(ends[0].max(ends[1]));
    }
    near <= far
}

impl BuildingInput {
    /// Put away, with what it had under way.
    pub(crate) fn put_away(&mut self) {
        *self = Self::default();
    }

    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Its lines, each with its colour, in the level.
    fn lines(&self, desk: &Desk<'_>) -> Vec<([Vec3; 2], [f32; 4])> {
        let Some((hand, at)) = shown(desk.building).filter(|_| self.on) else { return Vec::new() };
        let mut out = Vec::new();
        // What the level has is not drawn over again.
        if !desk.building.is_as_it_stands() {
            let colour = if hand.wrong().is_some() { WRONG } else { LINES };
            out.extend(hand.lines.iter().map(|ends| (ends.map(|p| at.point(p)), colour)));
        }
        if let Some(part) = hand.parts.iter().find(|p| self.marked.as_ref() == Some(&p.id)) {
            out.extend(hand.edges_of(part).map(|ends| (ends.map(|p| at.point(p)), HOT)));
        }
        for ring in hand.rims.iter().chain(&hand.pads) {
            let on = |p: Vec3| along(at.point(p), [0.0, 0.0, 1.0], OVER);
            out.extend((0..ring.len()).map(|i| ([on(ring[i]), on(ring[(i + 1) % ring.len()])], FOOT)));
        }
        out
    }

    /// Its lines, for the game to draw in its own frame.
    pub(super) fn world(&self, desk: &Desk<'_>, marks: &mut Marks) {
        for ([a, b], colour) in self.lines(desk).into_iter().chain(self.rooms_lines(desk)) {
            marks.line(a, b, colour, MARK_WIDTH);
        }
    }

    /// The arrows and what is said of the one in hand, over the picture
    /// `camera` drew; and the lines where no game draws them.
    pub(super) fn overlay(&self, ui: &Ui, desk: &Desk<'_>, camera: &Camera, origin: [f32; 2], size: [f32; 2], by_game: bool) {
        let aspect = size[0] / size[1].max(1.0);
        let place = |p: Vec3| {
            let s = camera.project(p, aspect)?;
            Some([origin[0] + s[0] * size[0], origin[1] + s[1] * size[1]])
        };
        let list = ui.get_window_draw_list();
        let clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
        if !by_game {
            for (ends, colour) in self.lines(desk).into_iter().chain(self.rooms_lines(desk)) {
                if let [Some(a), Some(b)] = ends.map(place) {
                    list.add_line(a, b, colour).thickness(1.0).build();
                }
            }
        }
        let Some((hand, at)) = shown(desk.building).filter(|_| self.on) else {
            drop(clip);
            drop(list);
            return self.rooms_overlay(ui, desk, camera, origin, size);
        };
        // Carried it cannot be pulled, and one change comes after another.
        if desk.building.is_carried() || desk.building.is_busy() || desk.building.adding().is_some() {
            return;
        }
        let mut chip = None;
        for handle in &hand.handles {
            let [foot, out] = grip(hand, &at, handle);
            let held = match &self.drag {
                Some(Drag::Handle { id, times, .. }) if *id == handle.id => Some(*times),
                _ => None,
            };
            let moved = along(foot, out, held.unwrap_or(0) as f32 * handle.notch);
            let (Some(a), Some(b)) = (place(moved), place(along(moved, out, long(hand)))) else { continue };
            let hot = held.is_some() || self.hot.as_ref() == Some(&handle.id);
            let colour = if hot { HOT } else { ARROW };
            if held.is_some_and(|times| times != 0)
                && let Some(from) = place(foot)
            {
                list.add_line(from, a, colour).thickness(1.0).build();
            }
            list.add_line(a, b, colour).thickness(3.0).build();
            for side in head(a, b) {
                list.add_line(b, side, colour).thickness(3.0).build();
            }
            crate::ui::kit::overlay::record_overlay_block(&format!("building {}", handle.id), [b[0] - 8.0, b[1] - 8.0], [16.0, 16.0]);
            if hot {
                let name = hand.called(handle);
                let words = match held {
                    Some(times) => format!("{name}: {}", pulled(handle, times)),
                    None if handle.adds || handle.drops => format!("{name}: drag it, or press for what fits there"),
                    None => format!("{name}: press for what fits there"),
                };
                chip = Some((words, [b[0] + size::ICON, b[1] - space::WORD]));
            }
        }
        if let Some((words, p)) = chip {
            super::picture_marks::tool_readout(ui, Area::new(origin, size), p, &words, t::TEXT);
        }
    }
}

impl ViewportView {
    /// Where the pointer meets the ground, or what the level has where it
    /// has no ground sheet, on the grid while that is on.
    fn building_ground(&self, stage: &dyn Stage, pointer: &Pointer) -> Option<Vec3> {
        let hit = stage.desk().terrain.hit(&pointer.ray);
        let p = hit.or_else(|| self.level_hit(stage, pointer).map(|h| h.point))?;
        let [x, y, _] = if self.snap.grid { snap_to_grid(p, self.snap.grid_step) } else { p };
        Some(rest(stage, [x, y], p[2]))
    }

    /// Its frame. `free` is a pointer on the picture and off every handle of
    /// the others. Answers whether the pointer was taken.
    pub(crate) fn building_input(&mut self, stage: &mut dyn Stage, pointer: &Pointer, press: Press, free: bool, size: [f32; 2]) -> bool {
        let input = &mut self.tools.building;
        (input.hot, input.hot_edge, input.is_over) = (None, None, false);
        if !self.tools.building.on || self.tool_armed() || stage.desk().building.is_busy() {
            self.tools.building.drag = None;
            return false;
        }
        if stage.desk().building.held().is_none() {
            self.tools.building.drag = None;
            return false;
        }
        let hand = stage.desk().building.hand().cloned();
        if let Some(drag) = self.tools.building.drag.take() {
            if press.cancel {
                if let Drag::Whole { was, .. } = drag {
                    stage.desk_mut().building.set_ghost(was);
                }
                return true;
            }
            if let Drag::Held { from, by, piece } = drag {
                let was = stage.desk().building.ghost();
                self.tools.building.drag = self.rooms_held(pointer, press, size, was, (from, by, piece));
                return true;
            }
            return self.building_drag(stage, pointer, press, hand.as_deref(), drag);
        }
        let ghost = stage.desk().building.ghost();
        let on_picture = pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
        // One that has just come in hand from a panel is to be seen before
        // the pointer is back on the picture.
        if !on_picture && ghost.is_none() {
            let before = Pointer::at(pointer.camera, BEFORE_THE_EYE, pointer.aspect);
            let at = self.building_ground(stage, &before);
            stage.desk_mut().building.set_ghost(at.map(|at| Stand { at, turn: 0.0 }));
        }
        if let Some((middle, radius)) = stage.desk_mut().building.first_seen() {
            let to = Camera { exact: None, ..frame_sphere(stage.desk().session.camera(), middle, radius) };
            self.camera.go_to(stage.desk_mut().session.camera_mut(), to);
            crate::perf::keep_drawing("building in hand");
        }
        if !free || !on_picture {
            return false;
        }
        if stage.desk().building.is_carried() || ghost.is_none() {
            let Some(at) = self.building_ground(stage, pointer) else { return false };
            let stand = Stand { at, turn: ghost.map_or(0.0, |g| g.turn) };
            stage.desk_mut().building.set_ghost(Some(stand));
            crate::perf::keep_drawing("building carried");
            if press.pressed {
                stage.desk_mut().building.carry(false);
                self.tools.building.drag = Some(Drag::Whole { by: [0.0; 2], was: Some(stand) });
            }
            return press.pressed;
        }
        let Some(at) = ghost else { return false };
        if let Some(rooms) = stage.desk().building.rooms().cloned() {
            return self.rooms_input(stage, pointer, press, &rooms, at, size);
        }
        let Some(hand) = hand else { return false };
        if let Some(puts) = stage.desk().building.adding() {
            let there = on_wall(&hand, &at, &pointer.ray).filter(|_| press.pressed);
            if let Some(there) = there {
                stage.desk_mut().building.add_next(None);
                self.tools.building.asked = Some(Asked::Adds(puts, there));
            }
            // A press beside it is not one that moves it.
            return press.pressed;
        }
        let over = under(&hand, &at, pointer, size);
        self.tools.building.hot = over.map(|h| h.id.clone());
        if !press.pressed {
            return false;
        }
        if let Some(handle) = over {
            let [foot, out] = grip(&hand, &at, handle);
            let from = axis_param(&pointer.ray, foot, out).unwrap_or(0.0);
            self.tools.building.drag = Some(Drag::Handle { id: handle.id.clone(), from, times: 0 });
            return true;
        }
        let on_it = meets(&hand, &at, &pointer.ray);
        // One the level has is only moved by a press on it.
        if !on_it && stage.desk().building.stands().is_some() {
            return false;
        }
        let Some(p) = self.building_ground(stage, pointer) else { return false };
        let by = if on_it { [at.at[0] - p[0], at.at[1] - p[1]] } else { [0.0; 2] };
        if !on_it {
            stage.desk_mut().building.set_ghost(Some(Stand { at: p, ..at }));
        }
        self.tools.building.drag = Some(Drag::Whole { by, was: ghost });
        true
    }

    /// One frame of a press that is down.
    fn building_drag(&mut self, stage: &mut dyn Stage, pointer: &Pointer, press: Press, hand: Option<&InHand>, mut drag: Drag) -> bool {
        let Some(at) = stage.desk().building.ghost() else { return true };
        match &mut drag {
            Drag::Whole { by, .. } => {
                let to = self.building_ground(stage, pointer).map(|p| [p[0] + by[0], p[1] + by[1], p[2]]);
                // A press that does not move leaves it just where it is.
                if let Some([x, y, z]) = to.filter(|p| (p[0] - at.at[0]).hypot(p[1] - at.at[1]) > STILL) {
                    let to = rest(stage, [x, y], z);
                    stage.desk_mut().building.set_ghost(Some(Stand { at: to, ..at }));
                }
            }
            Drag::Handle { id, from, times } => {
                let Some((hand, handle)) = hand.and_then(|hand| Some((hand, hand.handles.iter().find(|h| h.id == *id)?))) else {
                    return true;
                };
                let [foot, out] = grip(hand, &at, handle);
                if let Some(t) = axis_param(&pointer.ray, foot, out) {
                    *times = notches(t - *from, handle);
                }
            }
            Drag::Held { .. } => return true,
        }
        if !press.released {
            self.tools.building.drag = Some(drag);
            crate::perf::keep_drawing("building drag");
            return true;
        }
        if let Drag::Handle { id, times, .. } = drag {
            self.tools.building.asked = Some(if times == 0 { Asked::Fits(id) } else { Asked::Pull(id, times) });
        }
        true
    }
}

/// `at` on the ground sheet, or at `z` where there is none.
fn rest(stage: &dyn Stage, at: [f32; 2], z: f32) -> Vec3 {
    stage.desk().terrain.on_ground(at).unwrap_or([at[0], at[1], z])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::app::building::tests::with_one;

    const SIZE: [f32; 2] = [1600.0, 900.0];

    /// A hall in hand, put down round `at`, and the tool on.
    fn down(at: Vec3) -> (App, ViewportView) {
        let mut app = App::new();
        with_one(&mut app);
        app.building.set_ghost(Some(Stand { at, turn: 0.0 }));
        app.building.carry(false);
        let mut view = ViewportView::new();
        view.tools.building.on = true;
        (app, view)
    }

    /// Looking at `to` from above.
    fn camera(to: Vec3) -> Camera {
        Camera { target: to, distance: 40.0, ..Camera::default() }
    }

    fn at(camera: Camera, p: Vec3) -> Pointer {
        let aspect = SIZE[0] / SIZE[1];
        Pointer::at(camera, camera.project(p, aspect).expect("in the picture"), aspect)
    }

    fn frame(app: &mut App, view: &mut ViewportView, pointer: &Pointer, press: Press) -> bool {
        view.building_input(app, pointer, press, true, SIZE)
    }

    #[test]
    fn a_drag_of_an_arrow_pulls_and_a_press_asks_what_fits() {
        let stand = [12.0, 4.0, 0.0];
        let (mut app, mut view) = down(stand);
        let hand = app.building.hand().unwrap().clone();
        let ghost = app.building.ghost().unwrap();
        let end = hand.handles.iter().find(|h| h.id == "x-high").unwrap();
        let [foot, out] = grip(&hand, &ghost, end);
        let camera = camera(stand);
        let from = along(foot, out, long(&hand) * 0.9);
        let to = along(from, out, end.notch * 2.0);

        let press = Press { pressed: true, ..Press::default() };
        let release = Press { released: true, ..Press::default() };
        assert!(frame(&mut app, &mut view, &at(camera, from), press));
        assert!(view.tools.building.dragging());
        assert!(frame(&mut app, &mut view, &at(camera, to), Press::default()));
        assert_eq!(view.tools.building.asked, None, "not before it is let go");
        assert!(frame(&mut app, &mut view, &at(camera, to), release));
        assert_eq!(view.tools.building.asked.take(), Some(Asked::Pull("x-high".into(), 2)));

        frame(&mut app, &mut view, &at(camera, from), press);
        frame(&mut app, &mut view, &at(camera, from), release);
        assert_eq!(view.tools.building.asked.take(), Some(Asked::Fits("x-high".into())));

        // Escape lets go of it.
        frame(&mut app, &mut view, &at(camera, from), press);
        assert!(frame(&mut app, &mut view, &at(camera, to), Press { cancel: true, ..Press::default() }));
        assert!(!frame(&mut app, &mut view, &at(camera, to), release));
        assert_eq!(view.tools.building.asked, None);
    }

    /// Nothing of it was to be seen until the pointer came back from the panel.
    #[test]
    fn one_that_comes_in_hand_from_a_panel_is_seen_at_once() {
        let (mut app, mut view) = down([0.0; 3]);
        app.building.set_ghost(None);
        app.building.carry(true);
        app.terrain.lay_for_test(ground_edit::Recipe { at: [-8, -8], blocks: [16, 16], z: 0.0, steps: Vec::new(), pools: Vec::new() });
        let off = Pointer::at(camera([0.0; 3]), [1.2, 0.5], SIZE[0] / SIZE[1]);
        assert!(!frame(&mut app, &mut view, &off, Press::default()));
        assert!(app.building.ghost().is_some() && app.building.is_carried());
    }

    /// The camera goes to the whole of it, and is the person's from then on.
    #[test]
    fn the_camera_goes_once_to_one_that_comes_in_hand() {
        let stand = [300.0, 40.0, 0.0];
        let (mut app, mut view) = down(stand);
        view.camera.smooth = false;
        let off = Pointer::at(camera([0.0; 3]), [1.2, 0.5], SIZE[0] / SIZE[1]);
        frame(&mut app, &mut view, &off, Press::default());
        let hand = app.building.hand().unwrap().clone();
        let (seen, ghost) = (*app.session.camera(), app.building.ghost().unwrap());
        let size = hand.held.judged.size;
        assert!((seen.target[0] - stand[0]).hypot(seen.target[1] - stand[1]) < size[0].hypot(size[1]));
        for p in hand.lines.iter().flatten().filter(|p| p[2] >= 0.0) {
            let on = seen.project(ghost.point(*p), SIZE[0] / SIZE[1]).expect("before the eye");
            assert!(on.iter().all(|c| (0.0..=1.0).contains(c)), "{p:?} at {on:?}");
        }

        *app.session.camera_mut() = camera([0.0; 3]);
        app.building.set_ghost(Some(Stand { at: [0.0; 3], turn: 90.0 }));
        frame(&mut app, &mut view, &off, Press::default());
        assert_eq!(*app.session.camera(), camera([0.0; 3]));
    }

    #[test]
    fn a_press_on_a_wall_says_where_an_opening_goes() {
        let stand = [12.0, 4.0, 0.0];
        let (mut app, mut view) = down(stand);
        let hand = app.building.hand().unwrap().clone();
        let ghost = app.building.ghost().unwrap();
        let top = ghost.point([0.0, 0.0, hand.held.judged.size[2]]);
        let press = Press { pressed: true, ..Press::default() };
        app.building.add_next(Some(Puts::Opening));
        assert!(frame(&mut app, &mut view, &at(camera(stand), top), press));
        let asked = view.tools.building.asked.take();
        let Some(Asked::Adds(Puts::Opening, there)) = asked else { panic!("{asked:?}") };
        // From above it is the roof that is pressed, somewhere on it.
        assert!(there[0].abs() < 4.0 && there[1].abs() < 4.0, "{there:?}");
        assert_eq!(app.building.adding(), None, "one press adds one");
    }

    #[test]
    fn a_ray_meets_the_building_turned_as_it_stands() {
        let mut app = App::new();
        with_one(&mut app);
        let hand = app.building.hand().unwrap();
        let down = |x: f32, y: f32| Ray { origin: [x, y, 50.0], dir: [0.0, 0.0, -1.0] };
        // The hall is 7.5 along its front and 6 deep: its front faces +x.
        let square = Stand { at: [0.0; 3], turn: 0.0 };
        let turned = Stand { turn: 90.0, ..square };
        assert!(meets(hand, &square, &down(0.0, 3.6)) && !meets(hand, &square, &down(3.6, 0.0)));
        assert!(meets(hand, &turned, &down(3.6, 0.0)) && !meets(hand, &turned, &down(0.0, 3.6)));
    }

    #[test]
    fn a_drag_goes_no_further_than_what_can_be_had() {
        let mut app = App::new();
        with_one(&mut app);
        let hand = app.building.hand().unwrap();
        let mut end = hand.handles.iter().find(|h| h.id == "x-high").unwrap().clone();
        (end.notch, end.adds, end.drops) = (2.0, true, false);
        assert_eq!([0.9, 1.1, 5.0, -9.0, 1e6].map(|by| notches(by, &end)), [0, 1, 3, 0, NOTCHES]);
        end.notch = 0.0;
        assert_eq!(notches(5.0, &end), 0);
    }
}
