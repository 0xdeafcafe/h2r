//! A weapon in the hand: the gun with the points it is held by, dragged
//! where they go, and the pane of the same points as numbers, its scope and
//! the reach of its kind.

use std::sync::Arc;

use dear_imgui_rs::{Key, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview;

use super::{Does, Num, Request, buttons, fact, note, part, run};
use crate::app::in_hands::held::Held;
use crate::app::App;
use crate::app::model_view::{self, Orbit, Preset};
use crate::app::vr_desk::VrDesk;
use crate::app::vr_desk::hold::{Amount, CM_PER_UNIT, Docs, FURTHEST, Model, Point};
use crate::play::vr_bench::{Ab, BenchOp, Choice, Class, Hold as Reach, Slot};
use crate::ui::kit::button::Button;
use crate::ui::kit::field::{Change, Vector};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::marks::Over;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::{bar, feedback, tabs, touch};
use crate::ui::shell::Cx;

/// A metre is this much of a world unit's hundredths.
const M_PER_UNIT: f32 = CM_PER_UNIT / 100.0;
/// How far a key moves a point, in centimetres, and with Shift.
const STEP: [f32; 2] = [0.5, 0.1];
/// The lens is drawn with this many sides.
const SIDES: usize = 32;

/// The gun as it was last drawn, and what of.
struct Drawn {
    of: (usize, [u32; 3], [u32; 2], bool),
    id: ExternalTextureId,
    _texture: wgpu::Texture,
    camera: Camera,
}

#[derive(Default)]
pub(super) struct Gun {
    drawn: Option<Drawn>,
    /// The point dragged and where it has got to, among the models.
    grip: Option<(Point, [f32; 3])>,
    open: Open,
}

struct Open {
    points: bool,
    more: bool,
    scope: bool,
    reach: bool,
}

impl Default for Open {
    fn default() -> Self {
        Self { points: true, more: true, scope: true, reach: true }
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
        let point = 2.0 * self.camera.distance * (self.camera.fov_y * 0.5).tan() / self.size[1].max(1.0);
        let [_, right, up] = self.camera.basis();
        std::array::from_fn(|k| p[k] + (right[k] * by[0] - up[k] * by[1]) * point)
    }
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

impl Gun {
    /// The gun's picture, drawn again only when something of it changed.
    fn picture(&mut self, cx: &mut Cx<'_, '_>, held: &Arc<Held>, orbit: &Orbit, texels: [u32; 2]) -> Option<(TextureId, Camera)> {
        let lit = cx.app.lit();
        let of = (Arc::as_ptr(held) as usize, [orbit.yaw, orbit.pitch, orbit.zoom].map(f32::to_bits), texels, lit);
        if self.drawn.as_ref().is_none_or(|d| d.of != of) {
            let camera = orbit.camera(held.bounds, texels);
            let sphere = crate::app::anim::sphere_of(Some(held.bounds));
            let posed: Vec<preview::Posed<'_>> = std::iter::once(&held.gun).chain(&held.hands).map(|(piece, nodes)| preview::Posed { piece, nodes, sphere }).collect();
            let texture = preview::render_posed(cx.gpu.device, cx.gpu.queue, &posed, &camera, texels, model_view::BACKGROUND, lit);
            let id = cx.gpu.renderer.register_external_texture(&texture.create_view(&Default::default())).ok()?;
            if let Some(old) = self.drawn.replace(Drawn { of, id, _texture: texture, camera }) {
                let _ = cx.gpu.renderer.unregister_external_texture(old.id);
            }
        }
        self.drawn.as_ref().map(|d| (d.id.texture_id(), d.camera))
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        cx.app.vr_hold_model();
        let hold = &cx.app.vr_desk.hold;
        let Some(docs) = hold.docs().cloned() else {
            feedback::empty(ui, "vr-no-weapon", Icon::Weapon, "No weapon to hold", "The weapons with a grip in content/vr show here", None, room);
            return;
        };
        let held = match &hold.model {
            Model::Ready { held, .. } => Arc::clone(held),
            Model::Failed { why, .. } => {
                let hint = "Its points can still be set as numbers under Hold";
                feedback::empty(ui, "vr-no-gun", Icon::Warning, why, hint, None, room);
                return;
            }
            Model::None | Model::Reading { .. } => {
                feedback::empty(ui, "vr-gun-reading", Icon::Clock, "Reading the gun", "From the open level", None, room);
                return;
            }
        };
        let corner = ui.cursor_screen_pos();
        let scale = ui.io().display_framebuffer_scale();
        let texels = [0, 1].map(|i| (room[i] * scale[i]).round().max(1.0) as u32);
        let orbit = hold.orbit.unwrap_or_else(beside);
        let Some((texture, camera)) = self.picture(cx, &held, &orbit, texels) else {
            feedback::empty(ui, "vr-gun-undrawn", Icon::Warning, "The gun could not be drawn", "The graphics device gave no picture", None, room);
            return;
        };
        let seen = Seen { camera, size: room };
        let tip = Tip::new("The gun in the hand", "Drag a point to move it, with Shift along the barrel. Drag beside it to turn the gun, scroll to go nearer");
        let words = held.lacks.clone().unwrap_or_default();
        let hit = Stage { id: "vr-gun", tip, picture: Some(texture), icon: Icon::Weapon, words: &words, busy: false }.show(ui, room);

        let places: Vec<(Point, [f32; 2])> = Point::ALL.into_iter().filter_map(|p| Some((p, seen.at(held.stands(p.at(&docs)?))?))).collect();
        let over = Over::new(corner, room);
        let mouse = ui.io().mouse_pos();
        let near = hit.touch.hovered.then(|| places.iter().rev().find(|(_, at)| over.on_handle(*at, mouse)).map(|(p, _)| *p)).flatten();
        if let Some(p) = near.filter(|_| hit.touch.pressed) {
            cx.app.vr_desk.hold.point = p;
            self.grip = p.at(&docs).map(|at| (p, held.stands(at)));
        }
        if !hit.touch.held {
            self.grip = None;
        }
        let by = ui.io().mouse_delta();
        if let Some((point, at)) = &mut self.grip {
            if hit.turn != [0.0; 2] {
                *at = seen.slide(*at, by);
                let mut to = held.on_gun(*at);
                if let Some(was) = point.at(&docs).filter(|_| ui.io().key_shift()) {
                    to = [to[0], was[1], was[2]];
                }
                if let Err(why) = put(&mut cx.app.vr_desk, *point, to, true) {
                    cx.app.info(why);
                }
            }
        } else if hit.moved() && (hit.touch.held || hit.nearer != 1.0) {
            let mut to = orbit;
            // The arrows are the point's (`nudge`), not the gun's.
            if hit.touch.held {
                to.yaw -= hit.turn[0];
                to.pitch = (to.pitch + hit.turn[1]).clamp(-1.5, 1.5);
            }
            to.zoom = (to.zoom / hit.nearer).clamp(0.05, 20.0);
            cx.app.vr_desk.hold.orbit = Some(to);
        }

        if let Some(ring) = lens(&docs, &held, &seen) {
            over.outline(&[ring], cx.app.vr_desk.hold.point != Point::Eyepiece);
        }
        let picked = cx.app.vr_desk.hold.point;
        let hand = places.iter().find(|(p, _)| *p == Point::Hand).map(|(_, at)| *at);
        let named: Vec<(String, [f32; 2])> = places.iter().map(|(p, at)| (p.name().to_owned(), *at)).collect();
        for (p, at) in &places {
            let from = hand.filter(|_| *p == picked).unwrap_or(*at);
            over.handle(from, *at, near == Some(*p) || self.grip.is_some_and(|(g, _)| g == *p));
        }
        over.points(ui, &named, Some(picked.name()));
        touch::end_at(ui, [corner[0], corner[1] + room[1]]);
    }

    /// The same as numbers, with what no point says.
    pub(super) fn pane(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let Some((name, open)) = cx.app.vr_desk.hold.front() else {
            feedback::empty(ui, "vr-hold-none", Icon::Weapon, "No weapon is open", "The weapons with a grip in content/vr are under Weapon", None, room);
            return;
        };
        let name = crate::app::vr_desk::words(name);
        let (docs, saved) = (open.docs.clone(), open.saved.clone());
        let Open { points, more, scope, reach } = &mut self.open;
        touch::scroll(ui, "##vr-hold", room, || {
            part(ui, "vr-points", &name, "centimetres", points, || {
                for p in Point::ALL.into_iter().filter(|p| *p != Point::Eyepiece) {
                    point_row(cx, p, &docs, &saved);
                }
                note(ui, "Ahead, to the left and up, from the root of the gun. The right hand is in the running game at once, the rest when a level loads.");
            });
            part(ui, "vr-held", "How it is held", "", more, || {
                amount_row(cx, Amount::Roll, &docs, &saved);
                amount_row(cx, Amount::Settle, &docs, &saved);
                let two = docs.two_hands();
                fact(ui, "hands", "Held in", if two { "two hands" } else { "one hand" }, "Two hands turns the gun by where the left one is");
                let mut asked = false;
                let (words, does) = if two { ("One hand", "The left hand lets go of it") } else { ("Two hands", "The left hand takes it where the game's own left hand rests") };
                buttons(ui, || asked = Button::new("vr-hands", words, does).key(Bound::Own("T")).show(ui));
                if asked {
                    run(cx, Does::Hands);
                }
            });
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
            part(ui, "vr-reach", "Reach", "", reach, || reach_rows(cx));
        });
    }
}

fn point_row(cx: &mut Cx<'_, '_>, point: Point, docs: &Docs, saved: &Docs) {
    let ui = cx.ui;
    let Some(at) = point.at(docs) else { return };
    let was = point.at(saved);
    let mut cm = at.map(|v| v * CM_PER_UNIT);
    let words = |p: [f32; 3]| p.map(|v| format!("{:.1}", v * CM_PER_UNIT)).join(", ");
    let differs = was != Some(at);
    let change = if differs { Change::Everywhere } else { Change::None };
    let (id, before, value) = (format!("vr-point-{}", point.id()), was.map(words).unwrap_or_default(), words(at));
    let picked = cx.app.vr_desk.hold.point == point;
    let tip = Tip::new(point.name(), point.does());
    let property = Property { id: &id, tip, change, was: &before, value: &value, selected: picked, ..Property::default() };
    let mut moved = false;
    let hit = property.show(ui, |w, name| {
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
