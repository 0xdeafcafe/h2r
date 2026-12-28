//! A weapon in the hands: the gun with the points it is held by and the ring
//! that turns it, from outside or from the eye beside the original's own
//! view, with its reload, its melee and a throw played; the pane of the same
//! points as numbers, its scope and the reach of its kind; and the list of
//! the weapons, with those that have no hold yet.

use std::sync::Arc;
use std::time::Instant;

use dear_imgui_rs::{Key, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use scenario_edit::geometry::{Camera, Exact};
use scenario_edit::native_view::preview;

use super::{Does, Num, Request, buttons, fact, note, part, run};
use crate::app::in_hands::held::Held;
use crate::app::App;
use crate::app::model_view::{self, Orbit, Preset};
use crate::app::vr_desk::VrDesk;
use crate::app::vr_desk::hold::{Amount, CM_PER_UNIT, Docs, FURTHEST, LookFrom, Model, Moves, Point, Way, frame_at};
use crate::app::vr_desk::wear::{Shows, Wear};
use crate::app::vr_desk::words;
use crate::app::vr_desk::View;
use crate::play::vr_bench::{Ab, BenchOp, Choice, Class, Hold as Reach, Slot};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::{Change, Combo, Search, Vector};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len};
use crate::ui::kit::marks::Over;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::{bar, feedback, row, tabs};
use crate::ui::shell::Cx;

mod plane;

/// A metre is this much of a world unit's hundredths.
const M_PER_UNIT: f32 = CM_PER_UNIT / 100.0;
/// How far a key moves a point, in centimetres, and with Shift.
const STEP: [f32; 2] = [0.5, 0.1];
/// The lens and the ring that turns the gun are drawn with this many sides.
const SIDES: usize = 32;
/// How far that ring is from the right hand, in world units.
const RING: f32 = 0.05;
/// How the original looks at the gun: its field of view, from side to side
/// in four by three.
const ORIGINAL_FOV: f32 = crate::camera::DEFAULT_FOV;
/// Where the eye looks to begin with, up from ahead: at the gun.
const LOOKS_DOWN: f32 = -0.35;

/// The gun as it was last drawn, and what of: its read, the camera, the size,
/// the light and the frame of a movement.
struct Drawn {
    of: (usize, [u32; 10], [u32; 2], bool, Option<(Moves, usize)>),
    id: ExternalTextureId,
    _texture: wgpu::Texture,
}

/// What of the gun is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handle {
    Point(Point),
    /// Its turn about the barrel.
    Turn,
}

pub(super) struct Gun {
    /// The picture, and the original's beside it.
    drawn: [Option<Drawn>; 2],
    /// What is dragged and where it has got to, among the models.
    grip: Option<(Handle, [f32; 3])>,
    /// Which way the eye looks, off ahead.
    eye: [f32; 2],
    plane: plane::Projection,
    find: String,
    listed: Option<String>,
    fit_sections: [bool; 4],
    open: Open,
}

impl Default for Gun {
    fn default() -> Self {
        Self {
            drawn: [None, None], grip: None, eye: [0.0, LOOKS_DOWN], plane: Default::default(),
            find: String::new(), listed: None, fit_sections: [true, true, true, false], open: Open::default(),
        }
    }
}

struct Open {
    points: bool,
    more: bool,
    scope: bool,
    reach: bool,
    groups: [bool; 4],
    lacks: bool,
}

impl Default for Open {
    fn default() -> Self {
        Self { points: true, more: false, scope: false, reach: false, groups: [true, true, false, false], lacks: false }
    }
}

/// From the gun's left side, where the hands are seen best.
fn beside() -> Orbit {
    Orbit::from(Preset::Left)
}

/// The gun and where it is looked at from.
#[derive(Clone, Copy)]
struct Seen {
    camera: Camera,
    size: [f32; 2],
}

impl Seen {
    fn at(&self, p: [f32; 3]) -> Option<[f32; 2]> {
        self.camera.project(p, self.size[0] / self.size[1].max(1.0))
    }

    /// `p` moved by a drag of `by` points across the picture.
    fn slide(&self, p: [f32; 3], by: [f32; 2]) -> [f32; 3] {
        let ([ahead, right, up], eye) = (self.camera.basis(), self.camera.eye());
        let deep = (0..3).map(|k| (p[k] - eye[k]) * ahead[k]).sum::<f32>().max(1e-3);
        let point = match self.camera.ortho {
            Some(ortho) => ortho.span / self.size[0].max(1.0),
            None => 2.0 * deep * (self.camera.fov_y * 0.5).tan() / self.size[1].max(1.0),
        };
        std::array::from_fn(|k| p[k] + (right[k] * by[0] - up[k] * by[1]) * point)
    }
}

/// A camera at `eye`, for a picture `aspect` as wide as it is high.
fn at_eye(eye: [f32; 3], forward: [f32; 3], up: [f32; 3], fov_y: f32) -> Camera {
    Camera { fov_y, exact: Some(Exact { eye, forward, up, near: 0.01, far: 100.0 }), ortho: None, ..Camera::default() }
}

/// The view the original's own first person has: its models are posed round
/// its camera, which looks along the first axis.
fn original() -> Camera {
    let across = (ORIGINAL_FOV.to_radians() * 0.5).tan();
    at_eye([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 2.0 * (across * 0.75).atan())
}

/// The left eye of the headset, with its hands held as they begin and the
/// gun in them: where it is among the models, looking `look` off ahead.
fn headset(desk: &VrDesk, docs: &Docs, held: &Held, look: [f32; 2]) -> Camera {
    let tuning = &desk.tuning.now;
    let mut wear = Wear::default();
    (wear.head_m, wear.both, wear.shows) = (desk.wear.head_m, false, Shows::Nothing);
    wear.look(look[0], look[1]);
    let (gun, eye) = (wear.gun(tuning, &docs.grip), wear.eyes(tuning)[0]);
    let place = |p: [f32; 3]| held.stands(gun.on(p));
    let at = place(eye.at);
    let way = |v: [f32; 3]| {
        let to = place(std::array::from_fn(|k| eye.at[k] + v[k]));
        std::array::from_fn(|k| to[k] - at[k])
    };
    let [_, _, u, d] = eye.lens;
    at_eye(at, way(eye.forward), way(eye.up), u.atan() - d.atan())
}

/// Where the ring's handle is, in the gun's own frame: over the right hand,
/// the way the hand's own up is.
fn turn_at(docs: &Docs) -> [f32; 3] {
    let (p, (sin, cos)) = (docs.grip.grip.p, docs.grip.barrel.roll_deg.to_radians().sin_cos());
    [p[0], p[1] + sin * RING, p[2] + cos * RING]
}

/// The turn that has the ring's handle at `p`, in degrees.
fn turn_of(docs: &Docs, p: [f32; 3]) -> f32 {
    let hand = docs.grip.grip.p;
    (p[1] - hand[1]).atan2(p[2] - hand[2]).to_degrees()
}

/// The ring round the right hand, on the picture.
fn ring(docs: &Docs, held: &Held, seen: &Seen) -> Option<Vec<[f32; 2]>> {
    let hand = docs.grip.grip.p;
    (0..SIDES)
        .map(|n| {
            let (sin, cos) = (n as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
            seen.at(held.stands([hand[0], hand[1] + sin * RING, hand[2] + cos * RING]))
        })
        .collect()
}

/// Put `point` at `p` of the gun's frame, as one step with the moves before
/// it while it is `held`.
fn put(desk: &mut VrDesk, point: Point, p: [f32; 3], held: bool) -> Result<(), String> {
    let Some(mut docs) = desk.hold.docs().cloned() else { return Ok(()) };
    if !point.put(&mut docs, p) {
        return Err(format!("This gun has no {}", point.name().to_lowercase()));
    }
    desk.edit_docs(&format!("Move {}", point.name().to_lowercase()), docs, held)
}

/// The keys that move the picked point: along the barrel, up and down, and
/// to the side.
pub(super) fn nudge(ui: &Ui, app: &mut App) {
    let step = STEP[usize::from(ui.io().key_shift())] / CM_PER_UNIT;
    let mut by = [0.0; 3];
    for (key, axis, way) in [
        (Key::RightArrow, 0, 1.0),
        (Key::LeftArrow, 0, -1.0),
        (Key::PageUp, 1, 1.0),
        (Key::PageDown, 1, -1.0),
        (Key::UpArrow, 2, 1.0),
        (Key::DownArrow, 2, -1.0),
    ] {
        if ui.is_key_pressed(key) {
            by[axis] += way * step;
        }
    }
    let desk = &mut app.vr_desk;
    let point = desk.hold.point;
    let Some(at) = desk.hold.docs().and_then(|d| point.at(d)).filter(|_| by != [0.0; 3]) else { return };
    if let Err(why) = put(desk, point, std::array::from_fn(|i| at[i] + by[i]), true) {
        app.info(why);
    }
}

/// The scope's lens as a ring on the picture.
fn lens(docs: &Docs, held: &Held, seen: &Seen) -> Option<Vec<[f32; 2]>> {
    let eye = docs.sight.as_ref()?.eyepiece;
    // Two ways across its axis.
    let [x, y, z] = eye.axis;
    let side = if z.abs() < 0.9 { [y, -x, 0.0] } else { [0.0, z, -y] };
    let long = side.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !(long.is_finite() && long > 0.0) {
        return None;
    }
    let side = side.map(|v| v / long);
    let up = [y * side[2] - z * side[1], z * side[0] - x * side[2], x * side[1] - y * side[0]];
    let r = eye.radius_m / M_PER_UNIT;
    (0..SIDES)
        .map(|n| {
            let (sin, cos) = (n as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
            seen.at(held.stands(std::array::from_fn(|k| eye.p[k] + (side[k] * cos + up[k] * sin) * r)))
        })
        .collect()
}

/// The frame of the movement that plays now, and why it does not.
fn moving(app: &App, held: &Held) -> Result<Option<(Moves, usize)>, String> {
    let hold = &app.vr_desk.hold;
    match hold.moves.of(held) {
        None => Ok(None),
        Some(Err(why)) => Err(why.to_owned()),
        Some(Ok(moves)) => {
            crate::perf::keep_drawing("weapon's movement");
            let since = hold.moves_since.map_or_else(Default::default, |at| Instant::now().saturating_duration_since(at));
            Ok(Some((hold.moves, frame_at(since, moves.frames.len()))))
        }
    }
}

impl Gun {
    /// One of the two pictures, drawn again only when something of it
    /// changed.
    fn picture(&mut self, cx: &mut Cx<'_, '_>, n: usize, held: &Arc<Held>, camera: &Camera, texels: [u32; 2], frame: Option<(Moves, usize)>) -> Option<TextureId> {
        let lit = cx.app.lit();
        let ([forward, _, up], eye) = (camera.basis(), camera.eye());
        let mut bits = [camera.fov_y.to_bits(); 10];
        for (to, v) in bits.iter_mut().zip(eye.iter().chain(&forward).chain(&up)) {
            *to = v.to_bits();
        }
        let of = (Arc::as_ptr(held) as usize, bits, texels, lit, frame);
        if self.drawn[n].as_ref().is_none_or(|d| d.of != of) {
            let sphere = crate::app::anim::sphere_of(Some(held.bounds));
            let posed = frame.and_then(|(moves, at)| moves.of(held)?.ok()?.frames.get(at));
            let nodes = [&held.gun].into_iter().chain(&held.hands).enumerate().map(|(k, (piece, rest))| preview::Posed { piece, nodes: posed.map_or(rest, |f| &f[k]), sphere });
            let posed: Vec<preview::Posed<'_>> = nodes.collect();
            let texture = preview::render_posed(cx.gpu.device, cx.gpu.queue, &posed, camera, texels, model_view::BACKGROUND, lit);
            let id = cx.gpu.renderer.register_external_texture(&texture.create_view(&Default::default())).ok()?;
            if let Some(old) = self.drawn[n].replace(Drawn { of, id, _texture: texture }) {
                let _ = cx.gpu.renderer.unregister_external_texture(old.id);
            }
        }
        self.drawn[n].as_ref().map(|d| d.id.texture_id())
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let hold = &cx.app.vr_desk.hold;
        let editing = hold.from == LookFrom::Outside && hold.moves == Moves::Rest && hold.docs().is_some();
        if editing {
            dock.top(size::PANE_TOOLS, |_| self.plane.tools(cx));
        }
        dock.fill(|area| self.draw_picture(cx, area, editing));
    }

    fn draw_picture(&mut self, cx: &mut Cx<'_, '_>, area: Area, editing: bool) {
        let ui = cx.ui;
        let room = area.size();
        cx.app.vr_hold_model();
        let hold = &cx.app.vr_desk.hold;
        let Some(docs) = hold.docs().cloned() else {
            feedback::empty(ui, "vr-no-weapon", Icon::Weapon, "No weapon to hold", "The weapons with a grip in content/vr show here", None, room);
            return;
        };
        let held = match &hold.model {
            Model::Ready { held, .. } => Arc::clone(held),
            Model::Failed { why, .. } => {
                let hint = "Open a level with this weapon or set its points in Hold.";
                feedback::empty(ui, "vr-no-gun", Icon::Warning, "No first-person model to show", hint, None, room);
                crate::ui::kit::tips::says(ui, why);
                return;
            }
            Model::None | Model::Reading { .. } => {
                feedback::empty(ui, "vr-gun-reading", Icon::Clock, "Reading the gun", "From the open level", None, room);
                return;
            }
        };
        let from = hold.from;
        let flat = if editing { self.plane.camera(&mut cx.app.vr_desk, &held, &docs, room) } else { None };
        let orbit = cx.app.vr_desk.hold.orbit.unwrap_or_else(beside);
        let (frame, still) = match moving(cx.app, &held) {
            Ok(frame) => (frame, None),
            Err(why) => (None, Some(why)),
        };
        // The original's own view stands beside the headset's.
        let views = if from == LookFrom::Original { area.columns(&[Len::REST; 2], 0.0) } else { vec![area] };
        let view = views[0];
        let room = view.size();
        let corner = view.corners().0;
        let scale = ui.io().display_framebuffer_scale();
        let texels = [0, 1].map(|i| (room[i] * scale[i]).round().max(1.0) as u32);
        let camera = match from {
            LookFrom::Outside => flat.unwrap_or_else(|| orbit.camera(held.bounds, texels)),
            LookFrom::Eye | LookFrom::Original => headset(&cx.app.vr_desk, &docs, &held, self.eye),
        };
        let drawn = if flat.is_some() {
            self.plane.picture(cx, &held, camera, texels)
        } else {
            self.picture(cx, 0, &held, &camera, texels, frame)
        };
        let other = (from == LookFrom::Original).then(|| self.picture(cx, 1, &held, &original(), texels, frame)).flatten();
        let Some(texture) = drawn else {
            feedback::empty(ui, "vr-gun-undrawn", Icon::Warning, "The gun could not be drawn", "The graphics device gave no picture", None, area.size());
            return;
        };
        if let Some((other, view)) = other.zip(views.get(1)) {
            let tip = Tip::new("The original", "The gun as the original's own first person has it");
            view.draw(ui, |area| Stage { id: "vr-gun-original", tip, picture: Some(other), icon: Icon::Weapon, words: "The original's first person", busy: false }.show_as(ui, area.size(), &[], None));
        }
        let seen = Seen { camera, size: room };
        let rotate = flat.is_some() && self.plane.rotate;
        let tip = match from {
            LookFrom::Outside if rotate => Tip::new("Roll", "Drag left or right to turn the weapon about its barrel. The Roll field sets the same angle"),
            LookFrom::Outside if flat.is_some() => Tip::new("Grip", "Drag a point, with Shift along the barrel. Right-click a point to reset or copy it"),
            LookFrom::Outside => Tip::new("The gun in the hand", "Drag a point to move it, with Shift along the barrel. Drag beside it to turn the gun"),
            _ => Tip::new("From the headset's eye", "Drag a point to move it, with Shift along the barrel. Drag beside it to look round"),
        };
        let words = if flat.is_some() {
            String::new()
        } else {
            still.or_else(|| held.lacks.clone()).unwrap_or_else(|| if from == LookFrom::Original { "The headset's left eye".to_owned() } else { String::new() })
        };
        let (grid, step) = plane::grid(&seen, &held.root);
        let Some(hit) = view.draw(ui, |area| Stage { id: "vr-gun", tip, picture: Some(texture), icon: Icon::Weapon, words: &words, busy: false }.show_with(ui, area.size(), &grid)) else { return };

        // While the gun moves its points are where it rests.
        let places: Vec<(Point, [f32; 2])> = if frame.is_some() { Vec::new() } else { Point::ALL.into_iter().filter_map(|p| Some((p, seen.at(held.stands(p.at(&docs)?))?))).collect() };
        let turn = seen.at(held.stands(turn_at(&docs))).filter(|_| frame.is_none() && flat.is_none());
        let over = Over::new(corner, room);
        if flat.is_some() {
            if let Some(root) = seen.at(held.root.position) {
                over.square(root, false);
            }
            let scale = if rotate { format!("Roll {:.0}°", docs.grip.barrel.roll_deg) } else { format!("{step} cm grid") };
            over.title(ui, &scale, "");
        }
        let mouse = ui.io().mouse_pos();
        let under = || {
            let point = places.iter().rev().find(|(_, at)| over.on_handle(*at, mouse)).map(|(p, _)| Handle::Point(*p));
            point.or_else(|| turn.filter(|at| over.on_handle(*at, mouse)).map(|_| Handle::Turn))
        };
        let near = if hit.touch.hovered { under() } else { None };
        if hit.touch.pressed {
            self.grip = match near {
                _ if rotate => Some((Handle::Turn, [docs.grip.barrel.roll_deg, 0.0, 0.0])),
                Some(Handle::Point(p)) => {
                    cx.app.vr_desk.hold.point = p;
                    p.at(&docs).map(|at| (Handle::Point(p), held.stands(at)))
                }
                Some(Handle::Turn) => Some((Handle::Turn, held.stands(turn_at(&docs)))),
                None => None,
            };
        }
        if !hit.touch.held {
            self.grip = None;
        }
        let by = ui.io().mouse_delta();
        if let Some((what, at)) = &mut self.grip {
            if hit.turn != [0.0; 2] {
                let done = match what {
                    Handle::Turn => {
                        let roll = if rotate {
                            at[0] = (at[0] + by[0]).clamp(-180.0, 180.0);
                            at[0]
                        } else {
                            *at = seen.slide(*at, by);
                            turn_of(&docs, held.on_gun(*at))
                        };
                        let mut next = docs.clone();
                        Amount::Roll.put(&mut next, roll.round());
                        cx.app.vr_desk.edit_docs("Turn it about the barrel", next, true)
                    }
                    Handle::Point(point) => {
                        let mut to = held.on_gun(seen.slide(*at, by));
                        if let Some(was) = point.at(&docs).filter(|_| ui.io().key_shift()) {
                            to = [to[0], was[1], was[2]];
                        }
                        *at = held.stands(to);
                        put(&mut cx.app.vr_desk, *point, to, true)
                    }
                };
                if let Err(why) = done {
                    cx.app.info(why);
                }
            }
        } else if from != LookFrom::Outside {
            if hit.touch.held {
                self.eye = [self.eye[0] + hit.turn[0], (self.eye[1] - hit.turn[1]).clamp(-1.5, 1.5)];
            }
        } else if hit.moved() && (hit.touch.held || hit.nearer != 1.0) {
            let mut to = orbit;
            // The arrows are the point's (`nudge`), not the gun's.
            if hit.touch.held && flat.is_none() {
                to.yaw -= hit.turn[0];
                to.pitch = (to.pitch + hit.turn[1]).clamp(-1.5, 1.5);
            }
            to.zoom = (to.zoom / hit.nearer).clamp(0.05, 20.0);
            cx.app.vr_desk.hold.orbit = Some(to);
        }

        if frame.is_none() && flat.is_none() {
            if let Some(lens) = lens(&docs, &held, &seen) {
                over.outline(&[lens], cx.app.vr_desk.hold.point != Point::Eyepiece);
            }
            let turning = near == Some(Handle::Turn) || self.grip.is_some_and(|(g, _)| g == Handle::Turn);
            if let Some(ring) = ring(&docs, &held, &seen) {
                over.outline(&[ring], !turning);
            }
            if let Some(at) = turn {
                over.handle(at, at, turning);
                if turning {
                    over.points(ui, &[(format!("Turn {:.0}\u{b0}", docs.grip.barrel.roll_deg), at)], Some(""));
                }
            }
        }
        if frame.is_none() {
            if hit.touch.right_click(ui) && let Some(Handle::Point(p)) = near {
                cx.app.vr_desk.hold.point = p;
            }
            let picked = cx.app.vr_desk.hold.point;
            if let Some((_, p)) = places.iter().find(|(p, _)| *p == picked) {
                let centre = [0, 1].map(|i| corner[i] + p[i] * room[i]);
                let rect = crate::ui::kit::popup_anchor::Rect { min: centre.map(|v| v - 5.0), max: centre.map(|v| v + 5.0) };
                let asked = hit.touch.menu_key(ui) || (hit.touch.right_click(ui) && near == Some(Handle::Point(picked)));
                if let Some(_menu) = menu::context_at(ui, "vr-grip", rect, asked) {
                    point_menu(cx, picked);
                }
            }
        }
        let picked = cx.app.vr_desk.hold.point;
        let hand = places.iter().find(|(p, _)| *p == Point::Hand).map(|(_, at)| *at);
        let named: Vec<(String, [f32; 2])> = places.iter().map(|(p, at)| (p.name().to_owned(), *at)).collect();
        for (p, at) in &places {
            let from = hand.filter(|_| *p == picked).unwrap_or(*at);
            over.handle(from, *at, near == Some(Handle::Point(*p)) || self.grip.is_some_and(|(g, _)| g == Handle::Point(*p)));
        }
        over.points(ui, &named, Some(picked.name()));
    }

    /// Every weapon: those with a hold, and those of the open level that
    /// have none yet.
    pub(super) fn weapons(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let mut dock = Dock::new(ui, Area::here(ui, room));
        cx.app.vr_lacking();
        let hold = &cx.app.vr_desk.hold;
        let tip = Tip::new("Find a weapon", "Search by name or group. Return picks the first match and Escape clears the search");
        let (changed, typing) = dock.search(|area| {
            Search { tip, ..Search::new("vr-find-weapon", "Find a weapon", area.width()) }.show(ui, &mut self.find, &mut false)
        }).unwrap_or_default();
        let search = self.find.to_ascii_lowercase().replace('_', " ");
        let matches = |name: &str, group: &str| {
            let text = format!("{group} {name}").to_ascii_lowercase().replace('_', " ");
            search.split_whitespace().all(|word| text.contains(word))
        };
        let mut found = [const { Vec::new() }; 4];
        for name in &hold.names {
            let index = group_for(name);
            if matches(name, GROUPS[index]) {
                found[index].push(name);
            }
        }
        let current = hold.weapon.as_ref();
        let mut choose = None;
        let mut give = None;
        let Open { groups, lacks, .. } = &mut self.open;
        let looking = !search.trim().is_empty();
        if changed {
            *groups = [true, true, looking, looking];
            *lacks = looking;
        }
        // W and Undo can select a weapon in a folded group.
        if changed || self.listed.as_ref() != current {
            if let Some(name) = current {
                groups[group_for(name)] = true;
            }
            self.listed = current.cloned();
        }
        let enter = (typing || ui.is_item_deactivated()) && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
        dock.rest().scroll(ui, "##vr-weapons", |column| column.put(|_| {
            for (index, group) in found.iter().enumerate().filter(|(_, group)| !group.is_empty()) {
                let id = format!("vr-weapon-group-{index}");
                part(ui, &id, GROUPS[index], &group.len().to_string(), &mut groups[index], || {
                    for &name in group {
                        let id = format!("vr-weapon-{name}");
                        let shown = weapon_name(name);
                        let hit = row::Row::new(&id, &shown).list().icon(Icon::Weapon)
                            .changed(hold.dirty().any(|other| other == name.as_str()))
                            .selected(current == Some(name), cx.focused)
                            .does("Edit this weapon’s grip. W goes to the next weapon").show(ui);
                        if hit.clicked || hit.opened || (enter && choose.is_none()) {
                            choose = Some(name.clone());
                        }
                    }
                });
            }
            let missing = hold.lacking.tags.as_ref();
            let tags: Vec<_> = missing.and_then(|m| m.as_ref().ok()).into_iter().flatten()
                .filter(|tag| matches(tag.rsplit('\\').next().unwrap_or(tag), "No hold yet")).collect();
            if looking && tags.is_empty() {
                if found.iter().all(Vec::is_empty) {
                    note(ui, "No weapons match this search.");
                }
                return;
            }
            if matches!(missing, Some(Ok(_))) && tags.is_empty() {
                return;
            }
            let count = if tags.is_empty() { String::new() } else { tags.len().to_string() };
            part(ui, "vr-no-hold", "No hold yet", &count, lacks, || match missing {
                None => note(ui, if cx.app.session.is_open() { "Reading the weapons in this level." } else { "Open a level to find weapons without a hold." }),
                Some(Err(_)) => note(ui, "Could not read the weapons in this level."),
                Some(Ok(_)) => {
                    for tag in tags {
                        let id = format!("vr-lacks-{tag}");
                        let called = weapon_name(tag.rsplit('\\').next().unwrap_or(tag));
                        let hit = row::Row::new(&id, &called).list().icon(Icon::Weapon).dim(true).does(tag).trail(Icon::Add, "Give it a hold", "Creates a grip based on the selected weapon").show(ui);
                        let mut asked = hit.trail || hit.opened;
                        if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                            asked |= MenuRow::new("vr-give-hold", "Give it a hold").does("Creates a grip based on the selected weapon").icon(Icon::Add).show(ui);
                        }
                        if asked {
                            give = Some(tag.clone());
                        }
                    }
                }
            });
        }));
        let done = match (choose, give) {
            (Some(name), _) => cx.app.vr_desk.choose_weapon(&name),
            (None, Some(tag)) => cx.app.vr_new_hold(&tag).map(|_| ()),
            (None, None) => return,
        };
        match done {
            Ok(()) => cx.app.vr_desk.view = View::Weapons,
            Err(why) => cx.app.info(why),
        }
    }

    /// The same as numbers, with what no point says.
    pub(super) fn pane(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let Some((name, open)) = cx.app.vr_desk.hold.front() else {
            feedback::empty(ui, "vr-hold-none", Icon::Weapon, "No weapon is open", "The weapons with a grip in content/vr are under Weapon", None, room);
            return;
        };
        let name = weapon_name(name);
        let (docs, saved) = (open.docs.clone(), open.saved.clone());
        let Open { points, more, scope, reach, .. } = &mut self.open;
        Area::here(ui, room).scroll(ui, "##vr-hold", |column| column.put(|_| {
            part(ui, "vr-points", &name, "Hold", points, || {
                buttons(ui, || {
                    if let Some(way) = tabs::switch(ui, "vr-ways", &WAYS, Way::of(&docs) as usize) {
                        run(cx, Does::Way(Way::ALL[way]));
                    }
                });
                note(ui, "From the root, in centimetres");
                for p in Point::ALL.into_iter().filter(|p| *p != Point::Eyepiece) {
                    point_row(cx, p, &docs, &saved);
                }
                amount_row(cx, Amount::Roll, &docs, &saved);
                let live = cx.studio.play.play.vr_grip_confirmed(cx.app);
                let replay = cx.app.vr_desk.tour_headset.as_ref()
                    .is_some_and(|headset| headset.grip_revision == Some(cx.app.vr_desk.grip_revision));
                let state = if replay {
                    "Right hand live in the stand-in"
                } else if live {
                    "Right hand live in the solo game"
                } else {
                    "Live changes need the weapon equipped in a paired solo game"
                };
                let does = "The right hand moves once the game accepts the live edit";
                fact(ui, "hand-confirmed", state, "", does);
                let does = "The left hand, stock, muzzle and roll apply when the level loads";
                fact(ui, "other-contacts", "Muzzle and roll apply on level load.", "", does);
                buttons(ui, || {
                    if Button::new("vr-copy-hold", "Copy to like weapons…", "Copy the hand positions, roll and response time to weapons held the same way").show(ui) {
                        menu::open_below(ui, COPY_TO, false);
                    }
                    copy_menu(cx);
                });
            });
            if docs.two_hands() {
                part(ui, "vr-held", "Support hand", "", more, || {
                    amount_row(cx, Amount::Settle, &docs, &saved);
                });
            }
            part(ui, "vr-reach", "Reach", "From the shoulders", reach, || reach_rows(cx));
            super::fit_dials(cx, &mut self.fit_sections);
            part(ui, "vr-scope", "Scope", "", scope, || {
                if docs.sight.is_none() {
                    note(ui, "This gun has no scope to look through. One has to be added to the renderer first.");
                    return;
                }
                point_row(cx, Point::Eyepiece, &docs, &saved);
                for a in [Amount::Zoom, Amount::Lens, Amount::Engage, Amount::Release] {
                    amount_row(cx, a, &docs, &saved);
                }
                note(ui, "The scope is part of the game's build: a change shows after it is saved and the game is built.");
            });
        }));
    }
}

const COPY_TO: &str = "##vr-copy-to";

/// Which of the weapons held the same way take this hold: all, or one. Each
/// is one step of Undo, and Save writes every weapon it changed.
fn copy_menu(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some(_menu) = menu::popup(ui, COPY_TO) else { return };
    let like = cx.app.vr_desk.alike();
    menu::group(ui, "Held the same way");
    let none = like.is_empty().then_some("No other weapon is held this way");
    let all = format!("All {}", like.len());
    if MenuRow::new("vr-copy-all", &all).does("Holds every one of them like this").icon(Icon::Copy).key(Bound::Own("C")).off(none).show(ui) {
        run(cx, Does::CopyHold);
    }
    if !like.is_empty() {
        menu::rule(ui);
    }
    for name in &like {
        let words = weapon_name(name);
        if MenuRow::new(&format!("vr-copy-to-{name}"), &words).does("Holds this one like it").icon(Icon::Weapon).show(ui) {
            match cx.app.vr_desk.copy_hold(std::slice::from_ref(name)) {
                Ok(_) => cx.app.info(format!("{words} is held like it")),
                Err(why) => cx.app.info(crate::plain::told(&why)),
            }
        }
    }
}

const GROUPS: [&str; 4] = ["Sidearms", "Rifles", "Heavy weapons", "Other"];

fn group_for(name: &str) -> usize {
    match name {
        "magnum" | "plasma_pistol" | "smg" => 0,
        "battle_rifle" | "beam_rifle" | "covenant_carbine" | "plasma_rifle" | "sniper_rifle" | "brute_plasma_rifle" => 1,
        "brute_shot" | "flak_cannon" | "rocket_launcher" => 2,
        _ => 3,
    }
}

pub(super) fn weapon_name(name: &str) -> String {
    match name {
        "smg" => "SMG".to_owned(),
        _ => words(name),
    }
}

pub(super) const WAYS: [(&str, &str); 3] = [
    ("One hand", "The left hand lets go of it. T goes to the next"),
    ("Two hands", "The left hand takes it where the original's rests, and turns it. T goes to the next"),
    ("Shoulder", "Two hands, with its stock against the shoulder. T goes to the next"),
];

fn point_row(cx: &mut Cx<'_, '_>, point: Point, docs: &Docs, saved: &Docs) {
    let ui = cx.ui;
    let Some(at) = point.at(docs) else { return };
    let was = point.at(saved);
    let mut cm = at.map(|v| v * CM_PER_UNIT);
    let differs = was != Some(at);
    let change = if differs { Change::Everywhere } else { Change::None };
    let (id, before, value) = (format!("vr-point-{}", point.id()), was.map(position).unwrap_or_default(), position(at));
    let picked = cx.app.vr_desk.hold.point == point;
    let tip = Tip::new(point.name(), point.does());
    let property = Property { id: &id, tip, change, was: &before, value: &value, selected: picked, ..Property::default() };
    let mut moved = false;
    let hit = property.show(ui, |w, name| {
        let asked = name.asks_menu(ui);
        if asked {
            cx.app.vr_desk.hold.point = point;
        }
        if let Some(_menu) = menu::context_at(ui, &id, name.rect(), asked) {
            point_menu(cx, point);
        }
        let v = Vector { id: &id, tip, width: w, speed: 0.1, decimals: 1, unit: "", steers: false, change, off: None };
        moved = v.show(ui, &mut cm).changed;
        moved |= v.drag_all(ui, name, &mut cm);
    });
    let desk = &mut cx.app.vr_desk;
    if hit.selected || moved {
        desk.hold.point = point;
    }
    let to = if hit.reset { was } else { moved.then(|| cm.map(|v| v / CM_PER_UNIT)) };
    let to = to.or_else(|| read(hit.copied.as_deref()?));
    if let Some(to) = to.filter(|p| *p != at)
        && let Err(why) = put(desk, point, to, moved)
    {
        cx.app.info(why);
    }
}

fn point_menu(cx: &mut Cx<'_, '_>, point: Point) {
    let ui = cx.ui;
    let desk = &mut cx.app.vr_desk;
    let Some((_, open)) = desk.hold.front() else { return };
    let Some(at) = point.at(&open.docs) else { return };
    let saved = point.at(&open.saved);
    let why = match saved {
        None => Some("No position was saved for this point"),
        Some(p) if p == at => Some("Already at its saved position"),
        Some(_) => None,
    };
    let reset = MenuRow::new("vr-grip-reset", "Reset").icon(Icon::Undo)
        .does("Return this point to its saved position").off(why).show(ui);
    if MenuRow::new("vr-grip-copy", "Copy position").icon(Icon::Copy)
        .does("Copy ahead, left and up in centimetres").show(ui)
    {
        crate::ui::interact::set_system_text(ui, &position(at));
    }
    let from = crate::ui::interact::system_text(ui).as_deref().and_then(read);
    let paste = MenuRow::new("vr-grip-paste", "Paste position").icon(Icon::Paste)
        .does("Use three comma-separated numbers in centimetres")
        .off(from.is_none().then_some("Copy a position first")).show(ui);
    let to = if reset { saved } else if paste { from } else { None };
    if let Some(to) = to.filter(|p| *p != at) {
        desk.settle();
        if let Err(why) = put(desk, point, to, false) {
            cx.app.info(why);
        }
    }
}

fn position(p: [f32; 3]) -> String {
    p.map(|v| format!("{:.1}", v * CM_PER_UNIT)).join(", ")
}

/// Three numbers of another row, in centimetres.
fn read(words: &str) -> Option<[f32; 3]> {
    let all: Vec<f32> = words.split(',').map(|v| v.trim().parse().ok()).collect::<Option<_>>()?;
    let p: [f32; 3] = all.try_into().ok()?;
    p.iter().all(|v| v.is_finite()).then(|| p.map(|v| (v / CM_PER_UNIT).clamp(-FURTHEST, FURTHEST)))
}

fn amount_row(cx: &mut Cx<'_, '_>, amount: Amount, docs: &Docs, saved: &Docs) {
    let Some(now) = amount.of(docs) else { return };
    let id = format!("vr-amount-{}", amount.id());
    let decimals = usize::from(!matches!(amount, Amount::Roll | Amount::Settle));
    let row = Num { id: &id, name: amount.name(), does: amount.does(), unit: amount.unit(), ends: amount.ends(), decimals, was: Some(amount.of(saved).unwrap_or(now)), ..Num::default() };
    let Some(to) = row.show(cx.ui, now) else { return };
    let mut next = docs.clone();
    amount.put(&mut next, to);
    if let Err(why) = cx.app.vr_desk.edit_docs(&format!("Set {}", amount.name().to_lowercase()), next, true) {
        cx.app.info(why);
    }
}

fn class_words(class: Class) -> &'static str {
    match class {
        Class::OneHand => "one hand",
        Class::TwoHand => "two hands",
        Class::Shoulder => "the shoulder",
    }
}

type Part = fn(&mut Reach) -> &mut f32;

/// The numbers of a reach: id, name, what it does, unit, ends, decimals.
const REACH: [(&str, &str, &str, &str, [f32; 2], usize, Part); 7] = [
    ("in", "Reach, held", "How near the left hand has to be to hold the gun fully", "m", [0.0, 0.4], 2, |r| &mut r.support_in_m),
    ("out", "Reach, let go", "How far the left hand goes before the gun is free of it", "m", [0.0, 0.6], 2, |r| &mut r.support_out_m),
    ("ahead", "Shoulder ahead", "Where the shoulder is, ahead of the head", "m", [-0.3, 0.3], 2, |r| &mut r.shoulder[0]),
    ("aside", "Shoulder aside", "Where the shoulder is, out from the head", "m", [-0.3, 0.3], 2, |r| &mut r.shoulder[1]),
    ("up", "Shoulder up", "Where the shoulder is, up from the head", "m", [-0.3, 0.3], 2, |r| &mut r.shoulder[2]),
    ("steady", "Steadying", "How slow a hand has to be for its shake to be taken out. Lower is steadier", "Hz", [0.1, 10.0], 1, |r| &mut r.damping_cutoff_hz),
    ("follow", "Follows", "How soon a fast hand is followed all the way", "", [0.0, 10.0], 1, |r| &mut r.damping_beta),
];

/// The reach of the hands for the kind of weapon that is held: two sets,
/// one of them in force, tried against each other in the headset.
fn reach_rows(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some((class, pair)) = cx.studio.play.play.bench.current() else {
        note(ui, "How far the hands reach, and how steady the aim is, is set while a VR test runs.");
        return;
    };
    fact(ui, "class", "For weapons held with", class_words(class), "Each kind of weapon has a reach of its own. The rows below are for the weapon in the player's hands");
    let on = usize::from(pair.active == Slot::B);
    let mut asked = None;
    buttons(ui, || {
        if let Some(n) = tabs::switch(ui, "vr-set", &[("A", "The first set (B)"), ("B", "The second set (B)")], on) {
            asked = Some(Ab::Show([Slot::A, Slot::B][n]));
        }
        bar::next(ui);
        let other = pair.active.other();
        let words = format!("Copy to {}", other.name().to_uppercase());
        if Button::new("vr-set-copy", &words, "The other set becomes this one").show(ui) {
            asked = Some(Ab::Copy { from: pair.active, to: other });
        }
    });
    if let Some(op) = asked {
        cx.app.vr_desk.choose_reach();
        super::ask(cx, Request::Bench(BenchOp::Ab(op)));
    }
    let was = pair.get(pair.active);
    for (id, name, does, unit, ends, decimals, of) in REACH {
        let mut to = was;
        let place = of(&mut to);
        let Some(v) = (Num { id: &format!("vr-reach-{id}"), name, does, unit, ends, decimals, ..Num::default() }).show(ui, *place) else { continue };
        *place = v;
        if let Err(why) = cx.app.vr_desk.edit_reach(&name.to_lowercase(), (class, pair.active), was, to, true) {
            cx.app.info(why);
        }
    }
    let mut verdict = None;
    let words = format!("{} is", pair.active.name().to_uppercase());
    fact(ui, "verdict", &words, "against the other", "Written down with both sets, for whoever tunes them next");
    buttons(ui, || {
        for (id, words, choice) in [("vr-better", "Better", Choice::Better), ("vr-same", "The same", Choice::Same), ("vr-worse", "Worse", Choice::Worse)] {
            if Button::new(id, words, "Than the other set").show(ui) {
                verdict = Some(choice);
            }
            bar::next(ui);
        }
    });
    if let Some(choice) = verdict {
        super::ask(cx, Request::Bench(BenchOp::Verdict { choice, note: None }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{frames, key, page, press};
    use crate::script::{Button as Mouse, Step};

    #[test]
    fn a_search_picks_the_weapon_for_both_the_grip_and_its_fields() {
        page("vr-choose-grip", |h, app| {
            key(h, app, Key::Key2);
            assert!(h.scene.find("pane-vr-weapons>###vr-weapon-battle_rifle").is_ok());
            press(h, app, "pane-vr-weapons>##vr-find-weapon");
            h.step(app, &Step::Type("smg".into())).unwrap();
            frames(h, app, 3);
            assert!(h.scene.find("pane-vr-weapons>###vr-weapon-battle_rifle").is_err());
            press(h, app, "pane-vr-weapons>###vr-weapon-smg");
            assert_eq!(app.vr_desk.hold.weapon.as_deref(), Some("smg"));
            assert!(h.scene.find("pane-vr-hold>SMG###vr-points").is_ok());
            assert!(h.scene.find("pane-vr-grip>Right hand###vr-grip-point").is_ok());
            press(h, app, "pane-vr-grip>###vr-grip-view-2");
            assert!(h.scene.find("pane-vr-grip>##vr-grip-rotate").is_err());
            key(h, app, Key::Y);
            assert!(h.scene.find("pane-vr-grip>##vr-grip-rotate").is_ok());
        });
    }

    #[test]
    fn a_hold_is_copied_to_the_one_weapon_picked_from_those_held_alike() {
        page("vr-copy-hold", |h, app| {
            key(h, app, Key::Key2);
            let desk = &mut app.vr_desk;
            desk.choose_weapon("battle_rifle").unwrap();
            let docs = desk.hold.docs().unwrap().clone();
            let mut one = crate::app::vr_desk::hold::held_with(&docs, Way::OneHand, None).unwrap();
            assert!(Amount::Roll.put(&mut one, 7.0));
            desk.edit_docs("Hold it in one hand", one, false).unwrap();
            assert_eq!(desk.alike(), ["smg"]);
            frames(h, app, 3);
            press(h, app, "pane-vr-hold>###vr-copy-hold");
            assert!(h.scene.find("###menu-vr-copy-all").is_ok());
            press(h, app, "###menu-vr-copy-to-smg");
            app.vr_desk.choose_weapon("smg").unwrap();
            assert_eq!(Amount::Roll.of(app.vr_desk.hold.docs().unwrap()), Some(7.0));
            assert_eq!(app.vr_desk.step_name(true), Some("Copy the hold"));
        });
    }

    #[test]
    fn a_points_menu_and_the_grip_undo_share_the_field_edit() {
        page("vr-point-menu", |h, app| {
            key(h, app, Key::Key2);
            press(h, app, "win:pane-vr-grip@120,90");
            let hand = |app: &App| Point::Hand.at(app.vr_desk.hold.docs().unwrap()).unwrap();
            let was = hand(app);
            key(h, app, Key::UpArrow);
            let moved = hand(app);
            assert!((moved[2] - was[2] - 0.5 / CM_PER_UNIT).abs() < 1e-6);
            h.step(app, &Step::Click("pane-vr-hold>###vr-point-hand-name".into(), Mouse::Right)).unwrap();
            frames(h, app, 3);
            assert!(h.scene.find("###menu-vr-grip-copy").is_ok());
            press(h, app, "###menu-vr-grip-reset");
            assert_eq!(hand(app), was);
            press(h, app, "pane-vr-grip>##vr-grip-undo");
            assert_eq!(hand(app), moved);
            assert!(h.scene.find("pane-vr-hold>##vr-point-hand-mark").is_ok());
        });
    }

    #[test]
    fn a_row_is_read_back_as_it_is_written() {
        let p = read("30.5, -1.0, 2").unwrap();
        assert!((p[0] - 30.5 / CM_PER_UNIT).abs() < 1e-6 && p[1] < 0.0);
        assert_eq!(read("1, 2"), None);
        assert_eq!(read("1, x, 2"), None);
        assert_eq!(read("99999, 0, 0").unwrap()[0], FURTHEST);
    }

    #[test]
    fn a_drag_moves_a_point_across_the_picture_and_no_nearer() {
        let camera = beside().camera(([-0.1; 3], [0.1; 3]), [400, 300]);
        let seen = Seen { camera, size: [400.0, 300.0] };
        let to = seen.slide([0.0; 3], [40.0, 0.0]);
        let (a, b) = (seen.at([0.0; 3]).unwrap(), seen.at(to).unwrap());
        assert!(((b[0] - a[0]) * 400.0 - 40.0).abs() < 1.0, "{a:?} {b:?}");
        assert!((b[1] - a[1]).abs() * 300.0 < 1.0);
    }

    #[test]
    fn the_ring_turns_the_gun_by_where_its_handle_is_put() {
        let grip = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/vr/grips/magnum.grip.yaml");
        let mut docs = Docs { grip: workspace::vr_grip::parse(&std::fs::read_to_string(grip).unwrap()).unwrap(), sight: None };
        for roll in [0.0, 30.0, -90.0, 170.0] {
            docs.grip.barrel.roll_deg = roll;
            assert!((turn_of(&docs, turn_at(&docs)) - roll).abs() < 1e-3, "{roll}");
        }
    }

    #[test]
    fn the_original_looks_along_the_gun_and_takes_in_what_a_flat_screen_does() {
        let seen = Seen { camera: original(), size: [400.0, 300.0] };
        let mid = seen.at([1.0, 0.0, 0.0]).unwrap();
        assert!((mid[0] - 0.5).abs() < 1e-4 && (mid[1] - 0.5).abs() < 1e-4);
        let edge = seen.at([1.0, -(ORIGINAL_FOV.to_radians() * 0.5).tan(), 0.0]).unwrap();
        assert!((edge[0] - 1.0).abs() < 1e-3, "the right edge: {edge:?}");
    }

    #[test]
    fn every_row_of_the_reach_is_another_number() {
        let base = Reach { support_in_m: 0.1, support_out_m: 0.2, shoulder: [0.0; 3], damping_cutoff_hz: 1.0, damping_beta: 1.0 };
        let all: Vec<Reach> = REACH
            .iter()
            .map(|row| {
                let mut r = base;
                *(row.6)(&mut r) += 0.05;
                r
            })
            .collect();
        for (n, r) in all.iter().enumerate() {
            assert!(*r != base && !all[..n].contains(r));
        }
    }
}
