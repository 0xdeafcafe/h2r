//! **Steer in 3D** (docs/apps/studio/design/tags.md, "Steer in 3D"): the
//! dialog that places a camera, a marker, a bone or a joint over its model,
//! from outside or looking through it. [`crate::app::steer`] says what is
//! placed and writes it; the rig is the kit's ([`crate::ui::kit::steer`]).
//!
//! ```text
//! [From outside|Through the camera]              [light][fit]
//!                 the model, the rig
//!                                             [What it sees]
//! hint                [Back to x, y, z]  [Keep]  [Cancel]
//! ```
//!
//! What is steered is a draft ([`Held`]): Keep writes it in one undo step,
//! Cancel leaves the tag as it was.

use std::sync::Arc;

use dear_imgui_rs::{Key, Ui};
use map::TagId;
use scenario_edit::geometry::{Camera, Exact};
use scenario_edit::native_view::preview::Matrix;

use crate::app::App;
use crate::app::model_view::{self, Orbit, Posed};
use crate::app::steer::{Held, Place, angles};
use crate::app::tag_doc::TagEntry;
use crate::fields::model_view::Shots;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::dialog::{Body, Dialog, Foot};
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad as Inset, Stick};
use crate::ui::kit::pad::{Has, want};
use crate::ui::kit::stage::Stage;
use crate::ui::kit::steer::{self, Grip, Lens, Moved, Pad, Rig, Stand};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::still;
use crate::ui::kit::{bar, feedback, tabs};
use crate::ui::shell::Cx;
use crate::theme;

type V3 = [f32; 3];

const UP: V3 = [0.0, 0.0, 1.0];
/// Half the width and height of the game's picture, a unit from its camera:
/// 70 degrees across, at 4:3.
const GAME: [f32; 2] = [0.7, 0.525];
/// Looking through it: how far ahead a doubling of the wheel's zoom goes,
/// and world units a second with a key held.
const AHEAD: f32 = 0.45;
const FLY: f32 = 1.5;
/// What Shift makes of them.
const FINER: f32 = 0.1;

/// The dialog's state, and its pictures.
#[derive(Default)]
pub(in crate::ui) struct Steering {
    open: Option<Open>,
    #[cfg(not(feature = "native"))]
    waiting: Option<Pending>,
    shots: Shots,
}

/// The browser only retries an on-demand read for the same tag document.
#[cfg(not(feature = "native"))]
struct Pending {
    of: Option<u64>,
    asked: (TagId, String),
}

struct Open {
    /// The tag and the field it was asked from.
    asked: (TagId, String),
    place: Place,
    /// The document's edits `was` was read at.
    rev: u64,
    #[cfg(not(feature = "native"))]
    of: Option<u64>,
    was: Held,
    held: Held,
    grip: Grip,
    orbit: Orbit,
    /// It is looked through, not at.
    through: bool,
}

impl Open {
    fn new(app: &mut App, asked: (TagId, String)) -> Result<Self, String> {
        let place = app.steer_place(asked.0, &asked.1)?;
        let was = app.steer_read(&place)?;
        let rev = app.shown_tags().rev();
        Ok(Self {
            asked,
            place,
            rev,
            was,
            held: was,
            grip: Grip::default(),
            orbit: Orbit::default(),
            through: false,
            #[cfg(not(feature = "native"))]
            of: app.shown_tags().for_rev,
        })
    }

    /// The tag was edited under it: where the place is now, with what was
    /// steered kept.
    fn follow(&mut self, app: &mut App) -> Result<(), String> {
        #[cfg(not(feature = "native"))]
        if self.of != app.shown_tags().for_rev {
            return Err("The tag document changed while steering".to_owned());
        }
        let rev = app.shown_tags().rev();
        if self.rev == rev {
            return Ok(());
        }
        self.place = app.steer_place(self.asked.0, &self.asked.1)?;
        let was = app.steer_read(&self.place)?;
        if self.held == self.was {
            self.held = was;
        }
        (self.was, self.rev) = (was, rev);
        Ok(())
    }

    fn apply(&mut self, frame: &Matrix, moved: Moved) {
        match moved {
            Moved::By(by) => self.held.moved(frame, by),
            Moved::Turn(axis, angle) => self.held.turned(frame, axis, angle),
        }
    }

    /// So far leaned right, tilted down and turned left, of what it has.
    fn turned(&self, stand: &Matrix, by: V3) -> impl Iterator<Item = Moved> + use<> {
        let turns = self.place.turns();
        let axes = [stand.forward, stand.left, UP];
        (0..3).filter(move |n| turns[*n] && by[*n] != 0.0).map(move |n| Moved::Turn(axes[n], by[n]))
    }
}

/// The dialog, while one is asked for.
pub(super) fn draw(cx: &mut Cx<'_, '_>, on: &TagEntry) {
    let ui = cx.ui;
    #[cfg(feature = "native")]
    if let Some(asked) = cx.studio.tags.panel.steer.take() {
        match Open::new(cx.app, asked) {
            Ok(open) => cx.studio.tags.steer.open = Some(open),
            Err(why) => cx.app.error(why),
        }
    }
    let mut st = std::mem::take(&mut cx.studio.tags.steer);
    #[cfg(not(feature = "native"))]
    st.follow_request(cx, on.id);
    if st.open.is_none() {
        // The frame it closed in drew them.
        st.shots.forget(cx.gpu, &mut cx.studio.map_list);
    }
    if let Some(open) = &mut st.open {
        let title = format!("Steer {}###tag-steer", open.place.name);
        let mut want = open.asked.0 == on.id;
        if let Err(why) = open.follow(cx.app) {
            cx.app.error(why);
            want = false;
        }
        Dialog::new(&title).preview().show(ui, &mut want, |d| body(d, cx, &mut st.shots, open));
        if !want {
            st.open = None;
        }
    }
    cx.studio.tags.steer = st;
}

#[cfg(not(feature = "native"))]
impl Steering {
    fn follow_request(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) {
        let of = cx.app.shown_tags().for_rev;
        let asked = cx.studio.tags.panel.steer.take();
        let started = asked.is_some();
        if let Some(asked) = asked {
            self.waiting = Some(Pending { of, asked });
        }
        let Some(pending) = self.waiting.take().filter(|p| p.of == of && p.asked.0 == tag) else { return };
        match Open::new(cx.app, pending.asked.clone()) {
            Ok(open) => self.open = Some(open),
            Err(why) if crate::app::art_reads::is_reading(&why) => {
                self.waiting = Some(pending);
                if started {
                    cx.app.info("Reading the placement's model from the disc");
                }
                crate::perf::keep_drawing("the placement's model is reading");
            }
            Err(why) => cx.app.error(why),
        }
    }
}

/// The dialog's inside. Whether it is done with.
fn body(d: &Body<'_>, cx: &mut Cx<'_, '_>, shots: &mut Shots, open: &mut Open) -> bool {
    let ui = cx.ui;
    let posed = shots.posed(cx.app, open.place.of);
    let (has, pad) = controller(ui);
    let took = d.body(|| {
        let picture = Area::here(ui, [d.width(), d.preview_height()]);
        picture.draw(ui, |picture| match &posed {
            Ok(posed) => scene(cx, shots, posed, open, &pad, picture),
            Err(why) if crate::app::art_reads::is_reading(why) => {
                feedback::empty(ui, "tag-steer-reading", Icon::Mesh, "Reading the model", why, None, picture.size())
            }
            Err(why) => feedback::empty(ui, "tag-steer-none", Icon::Warning, "There is no picture of it", why, None, picture.size()),
        }).unwrap_or(false)
    });
    d.note(hint(has, open));
    let off = open.place.off.as_deref().or(posed.is_err().then_some("There is no picture to place it in"));
    let [x, y, z] = open.was.at;
    let words = format!("Back to {x:.2}, {y:.2}, {z:.2}");
    let back = Button::new("tag-steer-back", &words, "Puts it where it was when this opened, turned as it was")
        .off((open.held == open.was).then_some("It has not been moved"));
    let foot = d.actions("tag-steer", "Keep", false, off, Some(back));
    let foot = match foot {
        // Return on a part of the picture is that part's.
        Some(Foot::Does) if took => None,
        None if pad.leave => Some(Foot::Leaves),
        None if pad.keep && off.is_none() => Some(Foot::Does),
        foot => foot,
    };
    match foot {
        Some(Foot::Does) => {
            if let Err(why) = cx.app.steer_keep(&open.place, &open.held) {
                cx.app.error(why);
            }
            true
        }
        Some(Foot::Leaves) => true,
        Some(Foot::Other) => {
            open.held = open.was;
            false
        }
        None => false,
    }
}

/// The controller, asked for while the dialog is up.
fn controller(ui: &Ui) -> (Has, Pad) {
    let has = want();
    (has, if has == Has::Studio { steer::pad(ui, FLY) } else { Pad::default() })
}

/// What steers it, at the left of the foot.
fn hint(has: Has, open: &Open) -> &'static str {
    match (has, open.through) {
        (Has::Studio, _) => "Sticks move and turn it, triggers lift it, A keeps, B cancels",
        (Has::Game, _) => "The game has the controller. Drag it here instead",
        (Has::Nobody, true) => "Drag to turn it. W A S D fly it, Q and E down and up",
        (Has::Nobody, false) => "Drag a ring to turn it, or drag the middle to move it",
    }
}

/// The box round the model and where the place is.
fn round((lo, hi): (V3, V3), at: V3) -> (V3, V3) {
    (std::array::from_fn(|i| lo[i].min(at[i])), std::array::from_fn(|i| hi[i].max(at[i])))
}

/// The game's camera where the thing stands.
fn through(stand: &Matrix) -> Camera {
    let exact = Exact { eye: stand.position, forward: stand.forward, up: stand.up, near: 0.02, far: 2000.0 };
    Camera { target: stand.position, fov_y: 2.0 * GAME[1].atan(), exact: Some(exact), ..Camera::default() }
}

/// The model from where it is looked round, in a picture of `size`.
fn outside(posed: &Posed, orbit: &Orbit, size: [f32; 2]) -> Camera {
    model_view::camera_for(posed, orbit, size.map(|v| v.max(1.0) as u32))
}

/// What the kit's rig sees of a picture `size` big at `min` through `camera`.
pub(super) fn lens(camera: &Camera, min: [f32; 2], size: [f32; 2]) -> Lens {
    let [away, across, up] = camera.basis();
    Lens { eye: camera.eye(), across, up, away, tall: (camera.fov_y * 0.5).tan(), min, max: [min[0] + size[0], min[1] + size[1]] }
}

/// The game's shape inside `room`: its size.
fn framed(room: [f32; 2]) -> [f32; 2] {
    let wide = GAME[0] / GAME[1];
    let w = room[0].min(room[1] * wide).floor();
    [w, (w / wide).floor()]
}

/// The keys that fly it, held: ahead, left and up.
fn flown(ui: &Ui) -> V3 {
    if theme::posed().is_some() || ui.io().want_text_input() || ui.io().key_super() || ui.io().key_ctrl() || ui.io().key_alt() {
        return [0.0; 3];
    }
    let k = |key| f32::from(u8::from(ui.is_key_down(key)));
    let go = [k(Key::W) - k(Key::S), k(Key::A) - k(Key::D), k(Key::E) - k(Key::Q)];
    if go != [0.0; 3] {
        crate::perf::keep_drawing("steer");
    }
    // A long frame is no leap.
    let step = FLY * ui.io().delta_time().clamp(0.0, 0.1) * finer(ui);
    go.map(|v| v * step)
}

fn finer(ui: &Ui) -> f32 {
    if ui.io().key_shift() { FINER } else { 1.0 }
}

/// So far ahead, left and up of the way it stands.
fn along(stand: &Matrix, go: V3) -> Option<Moved> {
    let axes = [stand.forward, stand.left, stand.up];
    (go != [0.0; 3]).then(|| Moved::By(std::array::from_fn(|i| (0..3).map(|a| axes[a][i] * go[a]).sum())))
}

/// The picture and what steers it. Whether an overlay was pressed.
fn scene(cx: &mut Cx<'_, '_>, shots: &mut Shots, posed: &Arc<Posed>, open: &mut Open, pad: &Pad, area: Area) -> bool {
    let ui = cx.ui;
    let frame = open.place.frame(&posed.nodes);
    let stand = open.held.stand(&frame);
    open.orbit.on.get_or_insert_with(|| round(posed.bounds, stand.position));
    let lit = cx.app.lit();
    let mut asked: Vec<Moved> = Vec::new();

    let looks = open.through;
    let screen = if looks { area.stick(Stick::Centre, framed(area.size())) } else { area };
    let min = screen.corners().0;
    let size = screen.size();
    let overlay = area.pad(Inset::all(space::WORD));
    let corner_size = framed([overlay.width().min(size::LEFT.1[0]), overlay.height()]);
    let corner = overlay.stick(Stick::BottomRight, corner_size);
    let camera = if looks { through(&stand) } else { outside(posed, &open.orbit, size) };
    let picture = shots.shot(ui, cx.gpu, &mut cx.studio.map_list, "steer-view", posed, &camera, size, lit);
    let words = if picture.is_some() { "" } else { "The picture could not be drawn" };
    let [x, y, z] = open.held.at;
    let [turn, tilt, lean] = angles(&stand);
    let stands = format!("x {x:.2}   y {y:.2}   z {z:.2}");
    let faces = format!("turn {turn:.0}\u{b0}   tilt {tilt:.0}\u{b0}   lean {lean:.0}\u{b0}");
    screen.draw(ui, |_| {
        if looks {
            let tip = Tip::new("What it sees", "A drag turns it and the wheel goes ahead; so do the arrows, + and -. W A S D, Q and E fly it. Shift is finer");
            let hit = Stage { id: "tag-steer-through", tip, picture, icon: Icon::Camera, words, busy: false }.show_as(ui, size, &[], None);
            let [across, down] = hit.turn.map(|v| v * finer(ui));
            // The view follows the drag, as a look with the mouse does.
            asked.extend(open.turned(&stand, [0.0, down, -across]));
            asked.extend(along(&stand, [hit.nearer.ln() * AHEAD * finer(ui), 0.0, 0.0]));
            asked.extend(along(&stand, flown(ui)));
            let inset = screen.pad(Inset::all(space::WORD));
            let mut readout = Dock::new(ui, inset.stick(Stick::Bottom, [inset.width(), size::TOOL]));
            readout.gap(space::WORD);
            readout.cut(Edge::Right, Len::Is(corner.width()));
            readout.fill(|chip| {
                let ([left, _], [_, bottom]) = chip.corners();
                bar::facts(ui, [left, bottom], chip.width(), &stands, &faces);
            });
        } else {
            let (lo, hi) = posed.bounds;
            let long = (0..3).map(|i| (hi[i] - lo[i]).powi(2)).sum::<f32>().sqrt();
            let name = format!("The {}", open.place.noun);
            let rig = Rig {
                id: "tag-steer",
                name: &name,
                icon: if open.place.camera { Icon::Camera } else { Icon::Steer },
                stand: Stand { at: stand.position, axes: [stand.forward, stand.left, stand.up] },
                up: UP,
                lens: lens(&camera, min, size),
                sees: open.place.camera.then_some((GAME, (long * 0.35).clamp(0.2, 4.0))),
                turns: open.place.turns(),
            };
            let grips = rig.grips(ui);
            let tip = Tip::new("Round it", "A drag looks round and the wheel goes nearer; so do the arrows, + and -");
            let hit = Stage { id: "tag-steer-round", tip, picture, icon: Icon::Mesh, words, busy: false }.show_as(ui, size, &[], None);
            asked.extend(rig.show(ui, grips, &hit.touch, &mut open.grip));
            rig.readout(ui, [&stands, &faces]);
            if !open.grip.held() {
                open.orbit.turn(hit.turn, hit.nearer);
            }
        }
    });

    asked.extend(along(&stand, pad.go));
    let [round, down, right] = pad.turn;
    asked.extend(open.turned(&stand, [right, down, round]));

    let took = corners(cx, shots, posed, open, &stand, overlay, corner, lit);
    for moved in asked {
        open.apply(&frame, moved);
    }
    took
}

/// What stands over the picture: which view it is and the light at its top,
/// the other view in its corner. Whether one was pressed.
#[allow(clippy::too_many_arguments)]
fn corners(cx: &mut Cx<'_, '_>, shots: &mut Shots, posed: &Arc<Posed>, open: &mut Open, stand: &Matrix, area: Area, corner: Area, lit: bool) -> bool {
    let ui = cx.ui;
    let looks = open.through;
    let mut took = false;
    let from = format!("From the {}", open.place.noun);
    let views = [
        ("From outside", "Shows it over the model, with the rings that turn it"),
        if open.place.camera { ("Through the camera", "Shows what it sees") } else { (from.as_str(), "Shows what is in front of it") },
    ];
    let top = area.stick(Stick::Top, [area.width(), size::TOOL]);
    let mut dock = Dock::new(ui, top);
    dock.gap(space::WORD);
    let tools = dock.cut(Edge::Right, Len::Is(2.0 * size::TOOL));
    let left = dock.rest();
    left.stick(Stick::TopLeft, [tabs::strip_width(ui, &views), size::TOOL]).draw(ui, |bar| {
        still(ui, "##tag-steer-views", bar.size(), || {
            if let Some(n) = tabs::strip_tabs(ui, "tag-steer-view", &views, usize::from(looks)) {
                took = true;
                open.through = n == 1;
            }
        });
    });
    tools.draw(ui, |tools| {
        still(ui, "##tag-steer-tools", tools.size(), || {
            bar::action_group_spaced(ui, 0.0, |row| {
                if row.item(size::TOOL, |ui| Tool::new("tag-steer-light", Icon::Light, "Light", "Lights the picture, or shows its colours flat").switch(lit).show(ui)) {
                    took = true;
                    cx.actions.push(App::light_action(!lit));
                }
                let off = looks.then_some("It is looked through");
                if row.item(size::TOOL, |ui| Tool::new("tag-steer-fit", Icon::Fit, "See it whole", "Looks at the model and at it from where this opened").off(off).show(ui)) {
                    crate::ui::kit::touch::acted("fit");
                    took = true;
                    open.orbit = Orbit { on: Some(round(posed.bounds, stand.position)), ..Orbit::default() };
                }
            });
        });
    });
    corner.draw(ui, |corner| {
        let camera = if looks { outside(posed, &open.orbit, corner.size()) } else { through(stand) };
        let picture = shots.shot(ui, cx.gpu, &mut cx.studio.map_list, "steer-corner", posed, &camera, corner.size(), lit);
        still(ui, "##tag-steer-corner", corner.size(), || {
            let (words, does) = if looks { ("From outside", "A press looks at it from there") } else { ("What it sees", "A press looks through it") };
            if steer::sight(ui, "tag-steer-sees", Tip::new(words, does), picture, corner.size()) {
                took = true;
                open.through = !looks;
            }
        });
    });
    took
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stand() -> Matrix {
        Matrix { scale: 1.0, forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: UP, position: [4.0, 0.0, 1.0] }
    }

    #[test]
    fn it_goes_the_way_it_faces() {
        assert_eq!(along(&stand(), [0.0; 3]), None);
        assert_eq!(along(&stand(), [2.0, 0.0, 0.0]), Some(Moved::By([0.0, 2.0, 0.0])));
        assert_eq!(along(&stand(), [0.0, 1.0, 3.0]), Some(Moved::By([-1.0, 0.0, 3.0])));
    }

    #[test]
    fn what_it_sees_is_seen_from_where_it_stands() {
        let camera = through(&stand());
        assert_eq!(camera.eye(), [4.0, 0.0, 1.0]);
        // Ahead of it is the middle, and the game's edge is the picture's.
        let see = |p: V3| lens(&camera, [0.0; 2], [400.0, 300.0]).see(p).unwrap();
        let near = |a: [f32; 2], b: [f32; 2]| (0..2).all(|i| (a[i] - b[i]).abs() < 0.1);
        assert!(near(see([4.0, 5.0, 1.0]), [200.0, 150.0]));
        assert!(near(see([4.7, 1.0, 1.525]), [400.0, 0.0]), "{:?}", see([4.7, 1.0, 1.525]));
    }

    #[test]
    fn fitting_a_marker_keeps_both_its_model_and_its_position_in_view() {
        let bounds = ([-1.0, -2.0, 0.0], [1.0, 2.0, 3.0]);
        assert_eq!(round(bounds, [0.0, 0.0, 1.0]), bounds);
        assert_eq!(round(bounds, [4.0, 0.0, -1.0]), ([-1.0, -2.0, -1.0], [4.0, 2.0, 3.0]));
    }

    #[test]
    fn the_games_shape_fits_the_room() {
        assert_eq!(framed([800.0, 480.0]), [640.0, 480.0]);
        assert_eq!(framed([400.0, 480.0]), [400.0, 300.0]);
    }
}
