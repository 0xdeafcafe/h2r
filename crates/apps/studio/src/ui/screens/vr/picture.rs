//! What the running game's headset shows: the left eye, both, the player
//! from outside or the wide shot taken last, and the pane that sets the
//! camera and the shot. [`super::look`] is the picture with no game.

use std::time::Instant;

use agent_proto_vr::Projection;
use dear_imgui_rs::TextureId;

use super::{Num, Request, buttons, fact, look::Look, note, part, why_not};
use crate::app::vr_desk::{See, View};
use crate::play::vr::{VrOp, WIDE_SIZES};
use crate::play::vr_bench::{BenchOp, Orbit, OrbitPatch, SourceMode};
use crate::play::vr_editor::{EditorOp, STREAM_FPS};
use crate::ui::kit::button::{Button, check};
use crate::ui::kit::field::Combo;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, feedback, touch};
use crate::ui::shell::Cx;

/// How far the body's camera goes round for a radian of the stage's.
const ROUND: f32 = 40.0;
const NEAREST: f32 = 12.0;

pub(super) struct Picture {
    /// How much nearer an eye or a wide shot is looked at than whole.
    near: f32,
    /// Hold's left eye zoom is independent of Look's camera.
    fit_near: f32,
    open: [bool; 4],
}

impl Default for Picture {
    fn default() -> Self {
        Self { near: 1.0, fit_near: 1.0, open: [true; 4] }
    }
}

/// A picture to show: the part of it, and how wide that is for its height.
struct Shown {
    texture: TextureId,
    part: [[f32; 2]; 2],
    aspect: f32,
    words: String,
}

/// Why no shot can be taken.
pub(super) fn no_shot(cx: &Cx<'_, '_>) -> Option<&'static str> {
    let vr = &cx.studio.play.play.vr;
    if !vr.on() {
        Some("The game draws no eyes yet: stream to the headset first")
    } else {
        vr.busy().then_some("Waiting for the game")
    }
}

/// Take a wide shot and show it.
pub(super) fn shot(cx: &mut Cx<'_, '_>) -> Result<(), String> {
    if let Some(why) = no_shot(cx) {
        return Err(why.into());
    }
    let vr = &mut cx.studio.play.play.vr;
    let wide = vr.wide();
    cx.studio.play.play.request(Request::Vr(VrOp::CaptureWide(wide)));
    (cx.app.vr_desk.view, cx.app.vr_desk.see) = (View::Look, See::Wide);
    Ok(())
}

/// The middle of `[from, to]`, `near` times nearer.
fn nearer([from, to]: [f32; 2], near: f32) -> [f32; 2] {
    let (mid, half) = ((from + to) * 0.5, (to - from) * 0.5 / near.max(1.0));
    [mid - half, mid + half]
}

fn orbit_to(o: &Orbit, turn: [f32; 2], near: f32) -> OrbitPatch {
    let round = (o.azimuth_deg - turn[0] * ROUND + 180.0).rem_euclid(360.0) - 180.0;
    OrbitPatch {
        azimuth_deg: (turn[0] != 0.0).then_some(round),
        height_m: (turn[1] != 0.0).then(|| (o.height_m + turn[1]).clamp(Orbit::HEIGHT.0, Orbit::HEIGHT.1)),
        distance_m: (near != 1.0).then(|| (o.distance_m / near).clamp(Orbit::DISTANCE.0, Orbit::DISTANCE.1)),
    }
}

/// The game can draw an eye without a headset taking the stream.
fn source(mode: SourceMode, connected: bool) -> &'static str {
    match mode {
        SourceMode::Replay => "Left eye · Replay",
        SourceMode::Live if connected => "Left eye · Live",
        _ => "Left eye · Game",
    }
}

/// Two eyes arrive as one picture, the left first. Zoom within the
/// chosen part so the neighbouring eye never enters the view.
fn crop(view: &str, see: See, near: f32) -> [[f32; 2]; 2] {
    let across = if view == "eyes" && see == See::Eye { [0.0, 0.5] } else { [0.0, 1.0] };
    let (u, v) = (nearer(across, near), nearer([0.0, 1.0], near));
    [[u[0], v[0]], [u[1], v[1]]]
}

impl Picture {
    fn shown(cx: &mut Cx<'_, '_>, see: See, near: f32) -> Option<Shown> {
        let play = &mut cx.studio.play;
        if see == See::Body {
            let picture = cx.app.pairing.picture.as_mut()?;
            picture.poll(Instant::now());
            let texture = play.game_view.upload(picture, cx.gpu)?;
            let f = picture.frame()?;
            let o = play.play.bench.orbit;
            let words = format!("{:.0}\u{b0} round, {:.1} m away, {:.1} m up", o.azimuth_deg, o.distance_m, o.height_m);
            return Some(Shown { texture, part: [[0.0; 2], [1.0; 2]], aspect: f.width as f32 / f.height.max(1) as f32, words });
        }
        let of: &[&str] = if see == See::Wide { &["wide"] } else { &["eyes", "left"] };
        let shot = play.play.vr.shot.as_ref().filter(|s| of.contains(&s.view.as_str()))?;
        let texture = play.game_view.vr_shot(shot, cx.gpu)?;
        let part = crop(&shot.view, see, near);
        let [[left, top], [right, bottom]] = part;
        let [w, h] = shot.size.map(|v| v.max(1) as f32);
        let eye = if shot.view == "eyes" { shot.size[0] / 2 } else { shot.size[0] };
        let words = if see == See::Wide {
            let name = shot.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            format!("{name}, {} x {}", shot.size[0], shot.size[1])
        } else {
            format!("{eye} x {} for each eye, at most {:.0} times a second here", shot.size[1], play.play.editor.stream.fps)
        };
        Some(Shown { texture, part, aspect: w * (right - left) / (h * (bottom - top)), words })
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        if !cx.studio.play.play.displayed_link(cx.app).paired {
            return idle(cx);
        }
        let see = cx.app.vr_desk.see;
        let Some(shown) = Self::shown(cx, see, self.near) else { return Self::waiting(cx, see) };
        Self::stage(cx, "vr-picture", see, shown, &mut self.near);
    }

    /// The left eye the game sends, beside the same eye of the stand-in.
    /// Neither changes the camera or the number of eyes chosen under Look.
    pub(super) fn fitting(&mut self, cx: &mut Cx<'_, '_>, look: &mut Look) {
        let (ui, room) = (cx.ui, cx.room);
        let [x, y] = ui.cursor_screen_pos();
        let left = ((room[0] - size::PANE_GAP) * 0.5).floor().max(1.0);
        let height = room[1].max(1.0);
        cx.room = [left, height];
        self.fitting_eye(cx);
        let offset = left + size::PANE_GAP;
        ui.set_cursor_screen_pos([x + offset, y]);
        cx.room = [(room[0] - offset).max(1.0), height];
        look.fitting(cx);
        cx.room = room;
        touch::end_at(ui, [x, y + room[1]]);
    }

    fn fitting_eye(&mut self, cx: &mut Cx<'_, '_>) {
        // A previous stream's final shot can still be cached. Wait for
        // the first frame of the subscription owned by play::vr_editor.
        let play = &cx.studio.play.play;
        let stream = &play.editor.stream;
        let ready = play.can_stream_eyes() && play.vr.on() && stream.active() && stream.frames > 0;
        let shown = if ready { Self::shown(cx, See::Eye, self.fit_near) } else { None };
        let play = &cx.studio.play.play;
        let connected = play.vr.status.as_ref().is_some_and(|s| s.perf.transport.route.is_some() && s.pose_held);
        let title = if shown.is_some() { source(play.bench.source, connected) } else { "Left eye · Headset" };
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let room = cx.room;
        if !play.is_paired() {
            return idle(cx);
        }
        let Some(mut shown) = shown else { return Self::waiting(cx, See::Eye) };
        // Giving a weapon to the player is explicit. Choosing one on
        // the desk alone says nothing about what the player is holding.
        shown.words.clear();
        if let (Some(equipped), Some(selected)) = (&play.bench.equipped, &cx.app.vr_desk.hold.weapon)
            && equipped.name != *selected
        {
            shown.words = format!("Player holds {}", crate::app::vr_desk::words(&equipped.name));
        }
        Self::stage(cx, "vr-fit-eye", See::Eye, shown, &mut self.fit_near);
        let edge = space::edge();
        bar::facts(ui, [x + edge, y + edge + size::TOOL], (room[0] - 2.0 * edge).max(1.0), title, "");
        touch::end_at(ui, [x, y + room[1]]);
    }

    fn stage(cx: &mut Cx<'_, '_>, id: &str, see: See, shown: Shown, near: &mut f32) {
        let (ui, room) = (cx.ui, cx.room);
        let [x, y] = ui.cursor_screen_pos();
        let size = if room[0] / room[1].max(1.0) > shown.aspect { [room[1] * shown.aspect, room[1]] } else { [room[0], room[0] / shown.aspect] };
        let size = size.map(|v| v.floor().max(1.0));
        ui.set_cursor_screen_pos([x + ((room[0] - size[0]) * 0.5).floor(), y + ((room[1] - size[1]) * 0.5).floor()]);
        let tip = match see {
            See::Here => return,
            See::Eye => Tip::new("Left eye", "The game's left eye. Scroll or use + and - to zoom"),
            See::Both => Tip::new("Both eyes", "What the headset has, the left eye first. The wheel looks closer"),
            See::Body => Tip::new("The player", "Drag to walk round, scroll to come closer"),
            See::Wide => Tip::new("Wide shot", "The one taken last. The wheel looks closer"),
        };
        let stage = Stage { id, tip, picture: Some(shown.texture), icon: Icon::Headset, words: &shown.words, busy: false };
        let hit = stage.show_part(ui, size, &[], shown.part);
        touch::end_at(ui, [x, y + room[1]]);
        if !hit.moved() {
            return;
        }
        if see == See::Body {
            let patch = orbit_to(&cx.studio.play.play.bench.orbit, hit.turn, hit.nearer);
            cx.studio.play.play.request(Request::Bench(BenchOp::Orbit(patch)));
        } else {
            *near = (*near * hit.nearer).clamp(1.0, NEAREST);
        }
    }

    /// A game runs and its picture is not here.
    fn waiting(cx: &mut Cx<'_, '_>, see: See) {
        let (ui, room) = (cx.ui, cx.room);
        let play = &cx.studio.play.play;
        let on = Request::Vr(VrOp::Enable { lan: false });
        match see {
            See::Eye | See::Both if !play.can_stream_eyes() => {
                feedback::empty(ui, "vr-no-eyes", Icon::Headset, "No picture of the eyes", "This game build only shares its flat picture", None, room);
            }
            See::Eye | See::Both if !play.vr.on() => {
                let off = why_not(cx, &on);
                let hint = off.as_deref().unwrap_or("The game draws both eyes while it streams");
                let act = off.is_none().then_some(("Stream to the headset", "Draws both eyes and sends them to a headset on USB", Bound::Own("V")));
                if feedback::empty_keyed(ui, "vr-stream-on", Icon::Headset, "VR is off", hint, act, room) {
                    super::ask(cx, on);
                }
            }
            See::Wide => {
                let off = no_shot(cx);
                let act = off.is_none().then_some(("Wide shot", "Saves one wide picture from between the eyes", Bound::Own("F12")));
                if feedback::empty_keyed(ui, "vr-take-shot", Icon::Picture, "No wide shot yet", off.unwrap_or("It shows here once it is taken"), act, room)
                    && let Err(why) = shot(cx)
                {
                    cx.app.info(why);
                }
            }
            See::Here | See::Eye | See::Both | See::Body => {
                feedback::empty(ui, "vr-wait", Icon::Clock, "Waiting for the first picture", "A held game draws none: let it run", None, room);
            }
        }
    }

    /// What the pictures are set by.
    pub(super) fn pane(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let paired = cx.studio.play.play.is_paired();
        let game = (!paired).then_some("Start a VR test first");
        let [body, wide, eyes, preview] = &mut self.open;
        touch::scroll(ui, "##vr-view", room, || {
            part(ui, "vr-camera", "Body camera", "", body, || {
                let o = cx.studio.play.play.bench.orbit;
                let home = Orbit::default();
                let mut patch = OrbitPatch::default();
                let row = |id, name, does, ends: (f32, f32), decimals, unit, was| Num { id, name, does, unit, ends: [ends.0, ends.1], decimals, was: Some(was), off: game, ..Num::default() };
                patch.azimuth_deg = row("vr-round", "Round", "Where the camera stands round the player", (-180.0, 180.0), 0, "\u{b0}", home.azimuth_deg).show(ui, o.azimuth_deg);
                patch.distance_m = row("vr-away", "Away", "How far the camera is from the player", Orbit::DISTANCE, 1, "m", home.distance_m).show(ui, o.distance_m);
                patch.height_m = row("vr-up", "Up", "How high the camera is", Orbit::HEIGHT, 1, "m", home.height_m).show(ui, o.height_m);
                if patch != OrbitPatch::default() {
                    cx.studio.play.play.request(Request::Bench(BenchOp::Orbit(patch)));
                }
            });
            part(ui, "vr-wide", "Wide shot", "", wide, || wide_shot(cx));
            part(ui, "vr-eyes", "Shots of the eyes", "", eyes, || {
                let off = no_shot(cx);
                let mut take = None;
                buttons(ui, || {
                    for (id, words, view) in [("vr-shot-both", "Both eyes", "eyes"), ("vr-shot-left", "Left", "left"), ("vr-shot-right", "Right", "right")] {
                        if Button::new(id, words, "Saves the picture as the headset gets it").off(off).show(ui) {
                            take = Some(view);
                        }
                        bar::next(ui);
                    }
                });
                if let Some(view) = take {
                    cx.studio.play.play.request(Request::Vr(VrOp::Capture(view.into())));
                }
                let path = cx.studio.play.play.vr.shot.as_ref().map(|shot| &shot.path);
                let name = path.and_then(|p| p.file_name()).map_or_else(|| "none yet".to_owned(), |n| n.to_string_lossy().into_owned());
                let whole = path.map_or_else(|| "The picture saved last".to_owned(), |p| p.display().to_string());
                fact(ui, "shot", "Last", &name, &whole);
            });
            part(ui, "vr-preview", "In ick", "", preview, || {
                let fps = Num {
                    id: "vr-fps",
                    name: "Pictures",
                    does: "How often the eyes are shown here, at most. The headset itself is not slowed",
                    unit: "a second",
                    ends: [STREAM_FPS.0, STREAM_FPS.1],
                    off: game,
                    ..Num::default()
                };
                if let Some(fps) = fps.show(ui, cx.studio.play.play.editor.stream.fps) {
                    cx.studio.play.play.request(Request::VrEditor(EditorOp::Stream { on: None, fps: Some(fps) }));
                }
            });
        });
    }
}

/// The wide shot's settings, which are kept.
fn wide_shot(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let mut wide = cx.studio.play.play.vr.wide();
    let was = wide;
    let fov = Num {
        id: "vr-wide-fov",
        name: "Field of view",
        does: "How much the shot takes in, from side to side",
        unit: "\u{b0}",
        ends: [90.0, wide.projection.max_fov_deg()],
        ..Num::default()
    };
    if let Some(v) = fov.show(ui, wide.fov_deg) {
        wide.fov_deg = v;
    }
    let fixed = |id, tip| Property { id, tip, fixed: true, ..Property::default() };
    let tip = Tip::new("Projection", "How a wide view is laid flat. Rectilinear keeps lines straight and stretches the edges");
    fixed("vr-wide-how", tip).show(ui, |w, _| {
        let names = Projection::ALL.map(Projection::name);
        let on = Projection::ALL.iter().position(|p| *p == wide.projection).unwrap_or(0);
        if let Some(n) = Combo::new("vr-wide-how", tip, names[on], w).choose(ui, &names, on) {
            wide.projection = Projection::ALL[n];
        }
    });
    let tip = Tip::new("Size", "How many pixels the shot has");
    fixed("vr-wide-size", tip).show(ui, |w, _| {
        let names = WIDE_SIZES.map(|s| format!("{} x {}", s[0], s[1]));
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let on = WIDE_SIZES.iter().position(|s| *s == wide.size).unwrap_or(usize::MAX);
        let shown = format!("{} x {}", wide.size[0], wide.size[1]);
        if let Some(n) = Combo::new("vr-wide-size", tip, &shown, w).choose(ui, &names, on) {
            wide.size = WIDE_SIZES[n];
        }
    });
    for (id, name, does, on) in [
        ("vr-wide-level", "Level horizon", "Keeps the horizon level however the head is tilted", &mut wide.level),
        ("vr-wide-hud", "HUD in it", "Draws the HUD into the shot", &mut wide.hud),
    ] {
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        check(ui, id, &Tip::new(name, does), on, false, None);
        touch::end_at(ui, [x, ui.item_rect_max()[1]]);
    }
    if wide != was {
        cx.studio.play.play.vr.set_wide(wide);
    }
    note(ui, "It is one picture from between the eyes, with no split for the lenses.");
}

/// No game: the scene that would start, or why it does not.
pub(super) fn idle(cx: &mut Cx<'_, '_>) {
    let (ui, room) = (cx.ui, cx.room);
    let (request, off) = super::headset::start(cx);
    let (words, hint) = match super::headset::scene_line(cx) {
        Some((line, false)) => {
            feedback::empty(ui, "vr-starting", Icon::Clock, &line, "VR turns on when the game connects", None, room);
            return;
        }
        Some((why, true)) => ("The VR test did not start", why),
        None => ("No game is running", "The scene chosen under Headset opens in VR. The open document stays as it is".to_owned()),
    };
    let act = off.is_none().then_some(("Start VR test", "Starts the scene chosen under Headset, with VR on", Bound::Own("S")));
    if feedback::empty_keyed(ui, "vr-start-here", Icon::Headset, words, off.as_deref().unwrap_or(&hint), act, room) {
        cx.studio.play.play.request(request);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_eye_alone_is_no_evidence_of_a_live_headset() {
        assert_eq!(source(SourceMode::Live, false), "Left eye · Game");
        assert_eq!(source(SourceMode::None, true), "Left eye · Game");
        assert_eq!(source(SourceMode::Replay, true), "Left eye · Replay");
        assert_eq!(source(SourceMode::Live, true), "Left eye · Live");
    }

    #[test]
    fn fitting_zooms_only_the_left_eye_and_leaves_look_whole() {
        let picture = Picture { fit_near: 2.0, ..Picture::default() };
        assert_eq!(crop("eyes", See::Eye, picture.fit_near), [[0.125, 0.25], [0.375, 0.75]]);
        assert_eq!(crop("left", See::Eye, picture.fit_near), [[0.25; 2], [0.75; 2]]);
        assert_eq!(crop("eyes", See::Both, picture.near), [[0.0; 2], [1.0; 2]]);
    }

    #[test]
    fn looking_closer_keeps_the_middle_and_never_goes_past_the_edges() {
        assert_eq!(nearer([0.0, 0.5], 1.0), [0.0, 0.5]);
        assert_eq!(nearer([0.0, 0.5], 2.0), [0.125, 0.375]);
        assert_eq!(nearer([0.0, 1.0], 0.5), [0.0, 1.0]);
    }

    #[test]
    fn a_drag_goes_round_the_player_and_a_still_hand_asks_nothing() {
        let o = Orbit { azimuth_deg: 170.0, distance_m: 2.0, height_m: 1.0 };
        assert_eq!(orbit_to(&o, [0.0; 2], 1.0), OrbitPatch::default());
        let p = orbit_to(&o, [-1.0, 0.0], 2.0);
        assert_eq!((p.azimuth_deg, p.height_m, p.distance_m), (Some(-150.0), None, Some(1.0)));
        assert_eq!(orbit_to(&o, [0.0, 99.0], 1.0).height_m, Some(Orbit::HEIGHT.1));
    }
}
