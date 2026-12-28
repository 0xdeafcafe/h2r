//! The open level through a headset that is not there: both eyes at the lens
//! of the tuning, looked round by dragging, walked by keys or a controller,
//! with the hands, the menu and the HUD as things that are dragged. The
//! renderer alone draws it: no game runs for it.

use std::time::Instant;

use dear_imgui_rs::{Key, Ui};
use level_view::wire::Eye;

use super::{Does, bar, holding};
use crate::app::App;
use crate::app::vr_desk::wear::{M, Part, Shows, Sticks, Wear, dragged, seen};
use crate::app::vr_desk::{VrDesk, dials};
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::marks::Over;
use crate::ui::kit::pad::{self, Does as PadDoes};
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens as t;
use crate::ui::kit::{button, feedback, focus, start, tabs, touch};
use crate::ui::shell::Cx;

type V3 = [f32; 3];

/// Radians the head turns for a radian of the stage's: a drag across an eye
/// is about what that eye sees.
const TURN: f32 = 0.6;
/// How far a notch of the wheel moves a hand, in metres for each natural
/// logarithm of the stage's step.
const DEPTH: f32 = 0.5;

/// What of a part is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// The part itself: a hand is moved, a panel goes up and down.
    Whole,
    /// Its lower right corner: how wide it is.
    Corner,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Handle {
    part: Part,
    hold: Hold,
    at: V3,
}

#[derive(Default)]
pub(super) struct Look {
    /// What is dragged, in which eye.
    grip: Option<(Handle, usize)>,
    hide_hands: bool,
}

/// The sticks as the keys and the controller have them.
fn sticks(ui: &Ui, keys: bool, pad: &pad::Fly) -> Sticks {
    let down = |key| f32::from(u8::from(keys && ui.is_key_down(key)));
    let (side, on) = (down(Key::RightArrow) - down(Key::LeftArrow), down(Key::UpArrow) - down(Key::DownArrow));
    let aside = ui.io().key_shift();
    Sticks {
        ahead: (on + pad.go[2]).clamp(-1.0, 1.0),
        left: (pad.go[0] * -1.0 - if aside { side } else { 0.0 }).clamp(-1.0, 1.0),
        turn: (pad.stick + if aside { 0.0 } else { side }).clamp(-1.0, 1.0),
    }
}

/// Everything that can be taken hold of, the nearest to the hand last.
fn handles(wear: &Wear, desk: &VrDesk, hands: bool) -> Vec<Handle> {
    let tuning = &desk.tuning.now;
    let mut out = Vec::new();
    let mid = |c: &[V3; 4]| std::array::from_fn(|i| (c[0][i] + c[2][i]) * 0.5);
    if wear.hud {
        out.push(Handle { part: Part::Hud, hold: Hold::Corner, at: wear.hud(tuning)[2] });
    }
    if let Some(c) = wear.panel(tuning) {
        let part = if wear.shows == Shows::Screen { Part::Screen } else { Part::Menu };
        if part == Part::Menu {
            out.push(Handle { part, hold: Hold::Whole, at: mid(&c) });
        }
        out.push(Handle { part, hold: Hold::Corner, at: c[2] });
    }
    if hands {
        for (n, part) in [Part::Left, Part::Right].into_iter().enumerate() {
            out.push(Handle { part, hold: Hold::Whole, at: wear.hand(tuning, n) });
        }
    }
    out
}

/// The stand-in has no skinned body. Place its two shoulder sockets in
/// the body's frame, so turning the head leaves both arm origins still.
fn shoulder(desk: &VrDesk, n: usize) -> V3 {
    let mut body = desk.wear;
    body.yaw = 0.0;
    body.shoulder(&desk.tuning.now, n)
}

/// Hold compares left eyes. Look keeps its own one- or two-eye choice.
fn lenses(desk: &VrDesk, fitting: bool) -> Vec<Eye> {
    let mut wear = desk.wear;
    wear.both &= !fitting;
    wear.eyes(&desk.tuning.now)
}

/// The dials of a part: how wide it is, and how far away.
fn dials_of(part: Part) -> Option<(&'static str, &'static str)> {
    match part {
        Part::Left | Part::Right => None,
        Part::Menu => Some(("menu_width_m", "menu_distance_m")),
        Part::Screen => Some(("screen_width_m", "screen_distance_m")),
        Part::Hud => Some(("hud_width_deg", "hud_distance_m")),
    }
}

/// An angle that takes in `times` as much of a flat thing.
fn wider(deg: f32, times: f32) -> f32 {
    (2.0 * ((deg.to_radians() * 0.5).tan() * times.max(0.05)).atan()).to_degrees()
}

/// Turn the dial `id` to what `to` makes of it, as part of one drag.
fn turn(desk: &mut VrDesk, id: &str, to: impl FnOnce(f32) -> f32) -> Result<(), String> {
    let Some(dial) = dials::dial(id) else { return Ok(()) };
    let v = to(dial.of(&desk.tuning.now));
    desk.turn_dial(id, v, true)
}

/// A drag of `by` of an eye's picture on `handle`.
fn drag(desk: &mut VrDesk, handle: &mut Handle, eye: &Eye, by: [f32; 2], turns: bool) -> Result<(), String> {
    let moved = dragged(eye, handle.at, by);
    let (part, hold) = (handle.part, handle.hold);
    match (part, hold) {
        (Part::Left | Part::Right, _) => {
            let n = usize::from(part == Part::Right);
            if turns {
                let [l, r, u, b] = eye.lens;
                desk.wear.turn_hand(n, by[0] * (r - l), -by[1] * (u - b));
            } else {
                desk.wear.move_hand(n, moved);
            }
            Ok(())
        }
        (_, Hold::Whole) => turn(desk, "menu_drop_cm", |cm| cm - moved[2] * M * 100.0),
        (_, Hold::Corner) => {
            let Some((wide, _)) = dials_of(part) else { return Ok(()) };
            let tuning = desk.tuning.now;
            let corners = if part == Part::Hud { Some(desk.wear.hud(&tuning)) } else { desk.wear.panel(&tuning) };
            let Some([a, b, ..]) = corners else { return Ok(()) };
            let across: V3 = std::array::from_fn(|i| b[i] - a[i]);
            let long = across.iter().map(|v| v * v).sum::<f32>().max(1e-9);
            // It grows to both sides, so its corner goes half as far.
            let grown = 1.0 + 2.0 * (0..3).map(|i| moved[i] * across[i]).sum::<f32>() / long;
            turn(desk, wide, |v| if part == Part::Hud { wider(v, grown) } else { v * grown.max(0.05) })
        }
    }
}

/// The wheel over `handle`: a hand goes further out, a panel nearer.
fn nearer(desk: &mut VrDesk, handle: &Handle, eye: &Eye, by: f32) -> Result<(), String> {
    match dials_of(handle.part) {
        Some((_, away)) => turn(desk, away, |m| m / by),
        None => {
            let far = by.ln() * DEPTH / M;
            desk.wear.move_hand(usize::from(handle.part == Part::Right), eye.forward.map(|v| v * far));
            Ok(())
        }
    }
}

fn name_of(part: Part) -> &'static str {
    match part {
        Part::Left => "Left hand",
        Part::Right => "Right hand",
        Part::Menu => "Menu",
        Part::Screen => "Cutscene",
        Part::Hud => "HUD",
    }
}

/// What is said of the stand-in at the foot of the picture.
fn facts(desk: &VrDesk) -> (String, String) {
    let (wear, tuning) = (&desk.wear, &desk.tuning.now);
    let how = if wear.head_m < -0.2 { "Seated" } else { "Standing" };
    let mut words = vec![format!("eyes {:.2} m up", wear.eyes_m(tuning))];
    words.extend(wear.held_at(tuning).map(|why| why.to_lowercase()));
    let on = desk.hold.docs().and_then(|d| wear.gun(tuning, &d.grip).left);
    words.extend(on.map(|on| format!("left hand {:.0}% on the gun", on * 100.0)));
    (how.to_owned(), words.join(", "))
}

impl Look {
    /// The marks over one eye. The handle under the pointer, if any.
    fn marks(&self, ui: &Ui, desk: &VrDesk, eye: &Eye, over: &Over, all: &[Handle], hot: Option<Handle>) {
        let (wear, tuning) = (&desk.wear, &desk.tuning.now);
        let at = |p: V3| seen(eye, p);
        let is = |part| hot.is_some_and(|h| h.part == part);
        let outline = |corners: [V3; 4], hot: bool| {
            let round: Vec<[f32; 2]> = corners.into_iter().filter_map(at).collect();
            if round.len() == 4 {
                over.outline(&[round], !hot);
            }
        };
        if wear.hud {
            outline(wear.hud(tuning), is(Part::Hud));
        }
        if let Some(c) = wear.panel(tuning) {
            outline(c, is(Part::Menu) || is(Part::Screen));
        }
        if let Some(line) = wear.laser(tuning) {
            over.trace(&line.map(at), t::GOLD, false);
        }
        if let Some(line) = wear.way(tuning) {
            over.trace(&line.map(at), t::GOLD, true);
        }
        for h in all {
            let Some(p) = at(h.at) else { continue };
            let hot = hot.is_some_and(|x| (x.part, x.hold) == (h.part, h.hold));
            if h.hold == Hold::Corner {
                over.square(p, hot);
                continue;
            }
            let n = match h.part {
                Part::Left => 0,
                Part::Right => 1,
                _ => {
                    over.handle(p, p, hot);
                    continue;
                }
            };
            // The arm runs out of the picture: from where it is first seen.
            let shoulder = shoulder(desk, n);
            let from = [0.0, 0.2, 0.4, 0.6, 0.8].into_iter().find_map(|k| at(std::array::from_fn(|i| shoulder[i] + (h.at[i] - shoulder[i]) * k)));
            over.handle(from.unwrap_or(p), p, hot);
        }
        if let Some((h, p)) = hot.and_then(|h| Some((h, at(h.at)?))) {
            over.points(ui, &[(name_of(h.part).to_owned(), p)], Some(name_of(h.part)));
        }
    }

    pub(super) fn toggle_hands(&mut self) {
        self.hide_hands ^= true;
        if self.hide_hands && self.grip.is_some_and(|(h, _)| matches!(h.part, Part::Left | Part::Right)) {
            self.grip = None;
        }
    }

    pub(super) fn fitting(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let name = if cx.app.vr_desk.wear.head_m < -0.2 { "Stand-in · Seated" } else { "Stand-in · Standing" };
        let mut hands = !self.hide_hands;
        let tip = Tip::new("Hands", "Show the stand-in's hands and arms. Hiding them keeps the pose").key(Bound::Own("K"));
        let width = button::switch_width(ui, tip.name);
        let room = cx.room[0] - 2.0 * start::INSET - t::space::WORD;
        let name = if room >= width + start::title_width(ui, name) { name } else { "Stand-in" };
        if room >= width + start::title_width(ui, name) {
            if start::section(ui, name, cx.room[0], [width, t::size::button()], || {
                button::toggle(ui, "vr-fit-hands", &tip, &mut hands, false, None)
            }) {
                self.toggle_hands();
            }
        } else {
            start::section(ui, name, cx.room[0], [0.0; 2], || {});
        }
        self.stage(cx, true);
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        self.stage(cx, false);
    }

    fn stage(&mut self, cx: &mut Cx<'_, '_>, fitting: bool) {
        let (ui, room) = (cx.ui, cx.room);
        let open = cx.app.session.is_open();
        if !open && !fitting {
            let hint = "Preview the level and adjust your view without a headset or a running game.";
            let action = ("Choose a level", "Show the levels on Home");
            if feedback::empty(ui, "vr-look-none", Icon::Headset, "No level is open", hint, Some(action), room) {
                cx.studio.run_fix(ui, cx.app, crate::app::panel_state::Fix::ShowLevels, cx.actions);
            }
            return;
        }
        if open && !cx.app.vr_desk.wear.stands_in(cx.app.session.world_rev())
            && let Err(why) = cx.app.vr_stand()
        {
            cx.app.info(why);
            return;
        }
        let tuning = cx.app.vr_desk.tuning.now;
        let eyes = lenses(&cx.app.vr_desk, fitting);
        let count = eyes.len() as f32;
        let shape = Wear::shape(&tuning);
        let one = (room[0] / count).min(room[1] * shape).floor().max(1.0);
        let size = [one * count, (one / shape).floor().max(1.0)];
        let [x, y] = ui.cursor_screen_pos();
        let corner = [x + ((room[0] - size[0]) * 0.5).floor(), y + ((room[1] - size[1]) * 0.5).floor()];
        let scale = ui.io().display_framebuffer_scale();
        // The eyes are as wide as each other to the pixel.
        let per_eye = [(one * scale[0]).round().max(16.0) as u32, (size[1] * scale[1]).round().max(16.0) as u32];
        let texels = [per_eye[0] * eyes.len() as u32, per_eye[1]];

        let (texture, failed, unarmed) = if open {
            cx.app.vr_hold_model();
            let now = Instant::now();
            let held = cx.app.vr_gun_body();
            let unarmed = held.is_none();
            let view = &mut cx.app.pairing.level_view;
            view.look_through(eyes.clone(), held, texels, now);
            if let Some(picture) = view.place(now) {
                picture.poll(now);
            }
            let texture = view.through().and_then(|p| cx.studio.play.level_view.upload(p, cx.gpu));
            (texture, view.failure().map(str::to_owned), unarmed)
        } else {
            (None, None, true)
        };
        // With no picture yet, or none to be had, the hands and the panels
        // still stand where they are and are dragged.
        let words = match &failed {
            _ if !open => "Open a level to see the weapon",
            _ if texture.is_some() && fitting && unarmed => "No weapon model in view",
            _ if texture.is_some() => "",
            Some(_) => "The level could not be drawn",
            None => "Drawing the level",
        };

        ui.set_cursor_screen_pos(corner);
        let id = if fitting { "vr-fit-desk" } else { "vr-look" };
        let tip = Tip::new("Stand-in", "Drag to look, drag a hand to move it, scroll to reach or hold Shift to turn it. The arrows walk and turn in a level")
            .note(failed.as_deref().unwrap_or_default());
        let stage = Stage { id, tip, picture: texture, icon: if failed.is_some() { Icon::Warning } else { Icon::Headset }, words, busy: open && texture.is_none() && failed.is_none() };
        let hit = stage.show_as(ui, size, &[], None);
        let focused = !fitting || focus::owns(ui, hit.touch.id);
        let fly = if focused {
            pad::fly(ui, id, [corner, [corner[0] + size[0], corner[1] + size[1]]], PadDoes { slides: true, picked: None })
        } else {
            pad::Fly::default()
        };

        let overs: Vec<Over> = (0..eyes.len()).map(|n| Over::new([corner[0] + one * n as f32, corner[1]], [one, size[1]])).collect();
        let desk = &mut cx.app.vr_desk;
        let hands = !fitting || !self.hide_hands;
        let all = handles(&desk.wear, desk, hands);
        let mouse = ui.io().mouse_pos();
        let under = |n: usize| {
            let mine = mouse[0] >= corner[0] + one * n as f32 && mouse[0] < corner[0] + one * (n + 1) as f32;
            all.iter().rev().find(|h| mine && seen(&eyes[n], h.at).is_some_and(|p| overs[n].on_handle(p, mouse))).map(|h| (*h, n))
        };
        let near = hit.touch.hovered.then(|| (0..eyes.len()).find_map(under)).flatten();
        if hit.touch.pressed {
            self.grip = near;
        }
        if !hit.touch.held || self.grip.is_some_and(|(_, n)| n >= eyes.len()) {
            self.grip = None;
        }
        let by = ui.io().mouse_delta();
        let mut done = Ok(());
        if let Some((handle, n)) = &mut self.grip {
            if hit.turn != [0.0; 2] {
                done = drag(desk, handle, &eyes[*n], [by[0] / one, by[1] / size[1]], ui.io().key_shift());
            }
        } else if hit.touch.held && hit.turn != [0.0; 2] {
            desk.wear.look(hit.turn[0] * TURN, -hit.turn[1] * TURN);
        }
        // A handle goes with what it holds.
        if let Some((handle, _)) = &mut self.grip
            && let Some(to) = handles(&desk.wear, desk, hands).into_iter().find(|h| (h.part, h.hold) == (handle.part, handle.hold))
        {
            *handle = to;
        }
        if hit.nearer != 1.0
            && let Some((handle, n)) = self.grip.or(near)
        {
            done = nearer(desk, &handle, &eyes[n], hit.nearer);
        }
        if fly.look[1] != 0.0 {
            desk.wear.look(0.0, -fly.look[1]);
        }
        let hot = self.grip.or(near).map(|(h, _)| h);
        let desk = &cx.app.vr_desk;
        let all = handles(&desk.wear, desk, hands);
        for (eye, over) in eyes.iter().zip(&overs) {
            self.marks(ui, desk, eye, over, &all, hot);
        }
        if !fitting {
            let (name, words) = facts(desk);
            Over::new(corner, size).facts(ui, &name, &words);
        }
        touch::end_at(ui, [x, y + room[1]]);

        let keys = cx.focused && focused && super::free(ui) && !ui.io().key_ctrl() && !ui.io().key_super() && !ui.io().key_alt();
        if open {
            self.walk(cx.app, ui, sticks(ui, keys, &fly));
        }
        if let Err(why) = done {
            cx.app.info(why);
        }
    }

    fn walk(&self, app: &mut App, ui: &Ui, sticks: Sticks) {
        let dt = ui.io().delta_time().clamp(0.0, 0.1);
        let moved = app.vr_walk(sticks, dt);
        if moved || !sticks.still() || app.vr_desk.wear.moves() || (self.grip.is_some() && holding(ui)) {
            crate::perf::keep_drawing("vr stand-in");
        }
    }
}

/// The tools of the view, after its pictures.
pub(super) fn tools(cx: &mut Cx<'_, '_>) -> Option<Does> {
    let ui = cx.ui;
    let wear = cx.app.vr_desk.wear;
    let none = (!cx.app.session.is_open()).then_some("No level is open");
    let mut asked = None;
    let shows = [
        ("In play", "Nothing but the HUD is in the way. N goes to the next"),
        ("Menu", "The menu's panel, as it opens. N goes to the next"),
        ("Cutscene", "The screen a cutscene plays on. N goes to the next"),
    ];
    if let Some(n) = tabs::switch(ui, "vr-shows", &shows, wear.shows as usize) {
        cx.app.vr_desk.wear.show(Shows::ALL[n]);
    }
    bar::gap(ui);
    let all = [
        ("vr-both", Icon::Split, "Both eyes", "Draws the two eyes side by side, or the left one alone", "O", Some(wear.both), Does::Both),
        ("vr-hud", Icon::Layers, "HUD", "Shows where the HUD hangs", "H", Some(wear.hud), Does::Hud),
        ("vr-sit", Icon::Down, "Sit", "Puts the head where a seated one is, until the view is centred", "J", Some(wear.head_m < -0.2), Does::Sit),
        ("vr-centre", Icon::Target, "Centre", "As Menu held does: ahead is where the head looks, at a standing height", "C", None, Does::Centre),
        ("vr-hands-back", Icon::Repeat, "Hands back", "Puts both hands where they are held to begin with", "R", None, Does::Rest),
        ("vr-stand", Icon::Pin, "Stand where the World looks", "Stands on the ground under the World's camera", "U", None, Does::Stand),
    ];
    for (id, icon, name, does, key, on, act) in all {
        let tool = Tool::new(id, icon, name, does).key(Bound::Own(key)).off(none);
        if on.map_or(tool, |on| tool.switch(on)).show(ui) {
            asked = Some(act);
        }
        bar::next(ui);
    }
    asked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::vr_desk::VrDesk;

    fn desk() -> VrDesk {
        let mut desk = VrDesk::default();
        desk.wear.stand(1, [0.0; 3], 0.0);
        desk
    }

    fn eye(desk: &VrDesk) -> Eye {
        desk.wear.eyes(&desk.tuning.now)[0]
    }

    fn held(desk: &VrDesk, part: Part, hold: Hold) -> Handle {
        handles(&desk.wear, desk, true).into_iter().find(|h| (h.part, h.hold) == (part, hold)).unwrap()
    }

    #[test]
    fn fitting_shares_the_seat_and_left_lens_without_switching_look_to_one_eye() {
        let mut desk = desk();
        desk.wear.both = true;
        let standing = eye(&desk);
        desk.wear.sit(true);
        let seated = lenses(&desk, true);
        assert_eq!(seated, [eye(&desk)]);
        assert!(seated[0].at[2] < standing.at[2]);
        assert_eq!(lenses(&desk, false).len(), 2);
        desk.wear.centre();
        assert_eq!(lenses(&desk, true), [standing]);
    }

    #[test]
    fn hands_off_drops_a_hand_drag_and_keeps_the_pose_and_panel_handles() {
        let mut desk = desk();
        desk.wear.show(Shows::Menu);
        let hand = held(&desk, Part::Right, Hold::Whole);
        let mut look = Look { grip: Some((hand, 0)), ..Look::default() };
        let before = handles(&desk.wear, &desk, true);
        look.toggle_hands();
        assert_eq!(look.grip, None);
        let hidden = handles(&desk.wear, &desk, !look.hide_hands);
        assert!(hidden.iter().all(|h| !matches!(h.part, Part::Left | Part::Right)));
        assert!(hidden.iter().any(|h| h.part == Part::Menu));
        assert!(hidden.iter().any(|h| h.part == Part::Hud));
        assert_eq!(hidden.len() + 2, before.len());
        look.toggle_hands();
        assert_eq!(handles(&desk.wear, &desk, !look.hide_hands), before);
    }

    #[test]
    fn the_shoulders_follow_body_heading_while_the_head_looks_around() {
        let mut desk = desk();
        let shoulders = |desk: &VrDesk| [0, 1].map(|n| shoulder(desk, n));
        let before = shoulders(&desk);
        desk.wear.look(0.7, -0.5);
        assert_eq!(shoulders(&desk), before);
        desk.wear.centre();
        assert_ne!(shoulders(&desk), before);
    }

    #[test]
    fn a_hand_follows_the_pointer_and_with_shift_it_turns() {
        let mut desk = desk();
        let (eye, mut h) = (eye(&desk), held(&desk, Part::Right, Hold::Whole));
        let was = seen(&eye, h.at).unwrap();
        drag(&mut desk, &mut h, &eye, [0.1, -0.05], false).unwrap();
        let now = seen(&eye, held(&desk, Part::Right, Hold::Whole).at).unwrap();
        assert!((now[0] - was[0] - 0.1).abs() < 1e-3 && (now[1] - was[1] + 0.05).abs() < 1e-3, "{was:?} {now:?}");
        let before = desk.wear.hands[1];
        drag(&mut desk, &mut h, &eye, [0.1, 0.0], true).unwrap();
        let after = desk.wear.hands[1];
        assert!(after.at == before.at && after.yaw < before.yaw, "it points further right");
    }

    #[test]
    fn a_corner_makes_a_panel_as_wide_as_the_pointer_has_it() {
        let mut desk = desk();
        desk.wear.show(Shows::Menu);
        for part in [Part::Menu, Part::Hud] {
            let (eye, mut h) = (eye(&desk), held(&desk, part, Hold::Corner));
            let was = seen(&eye, h.at).unwrap();
            drag(&mut desk, &mut h, &eye, [-0.04, 0.0], false).unwrap();
            let now = seen(&eye, held(&desk, part, Hold::Corner).at).unwrap();
            assert!((now[0] - was[0] + 0.04).abs() < 2e-3, "{part:?} {was:?} {now:?}");
        }
        desk.settle();
        assert!(desk.step(true).is_some() && desk.step(true).is_some() && !desk.dirty(), "a step each, and both go back");
    }

    #[test]
    fn the_menu_goes_down_with_the_pointer_and_the_wheel_brings_it_nearer() {
        let mut desk = desk();
        desk.wear.show(Shows::Menu);
        let (eye, mut h) = (eye(&desk), held(&desk, Part::Menu, Hold::Whole));
        let was = desk.tuning.now.menu;
        drag(&mut desk, &mut h, &eye, [0.0, 0.05], false).unwrap();
        assert!(desk.tuning.now.menu.drop_m > was.drop_m);
        nearer(&mut desk, &h, &eye, 1.25).unwrap();
        assert!(desk.tuning.now.menu.distance_m < was.distance_m);
    }

    #[test]
    fn a_wider_flat_thing_takes_in_less_than_twice_the_angle() {
        assert!((wider(60.0, 1.0) - 60.0).abs() < 1e-3);
        assert!((wider(90.0, 2.0) - 126.87).abs() < 0.01);
    }
}
