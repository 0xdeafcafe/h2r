//! The Preview pane's **Drive**, **Fire** and **Damage** tabs
//! (docs/apps/studio/design/tags.md, "Trying it in the game"). The offline
//! preview stays in place until the trial has a fresh game picture.

use std::sync::Arc;
use std::time::Instant;

use dear_imgui_rs::{Key, MouseButton, PopupQueryFlags, TextureId, Ui, sys};
use map::TagId;

use super::preview::model;
use crate::app::game_window::Surface;
use crate::app::model_damage::hit::{Blow, Hurt};
use crate::app::model_damage::plan::Plan;
use crate::app::{App, tag_tree};
use crate::play::need::{self, Need};
use crate::play::pane_size;
use crate::play::picture::State;
use crate::play::try_it::{self, Kind, Op, Part, Place};
use crate::ui::{game_view, interact};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool, toggle};
use crate::ui::kit::menu;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct TrialUi {
    /// A command refused before the game could take it.
    error: Option<String>,
    /// A request waiting for the open level's game to start.
    waiting: bool,
    gun: Option<TagId>,
    next: Option<Kind>,
    trace: Trace,
}

impl TrialUi {
    /// A trial owns the player until its Stop has put the level back.
    pub(super) fn switch(&mut self, app: &mut App, tag: TagId, from: Option<Kind>, to: Option<Kind>) {
        self.error = None;
        self.trace = Trace::default();
        let vehicle = app.tags.tag(tag).is_some_and(|t| &t.group.0 == b"vehi");
        let subject = if vehicle && from == Some(Kind::Fire) { self.gun } else { Some(tag) };
        let owns = from.zip(subject).is_some_and(|(k, t)| app.pairing.trying.on == Some((k, t)) || try_it::waits(app, k, t));
        if owns {
            self.error = try_it::request(app, Op::Stop).err();
        }
        self.next = if vehicle && (owns || self.next.is_some()) && self.error.is_none() { to } else { None };
        self.waiting = false;
    }
}

#[derive(Default)]
struct Trace {
    subject: Option<(u64, String)>,
    points: std::collections::VecDeque<(u64, f32)>,
    frozen: Option<(Vec<(u64, f32)>, usize)>,
    rate: f64,
}

impl Trace {
    fn push(&mut self, thing: &str, (epoch, tick, rate, speed): (u64, u64, f64, f32)) {
        if self.subject.as_ref().is_none_or(|(e, id)| *e != epoch || id != thing)
            || self.points.back().is_some_and(|(t, _)| *t > tick) || rate != self.rate {
            *self = Self { subject: Some((epoch, thing.into())), rate, ..Self::default() };
        }
        if self.points.back().is_some_and(|(t, _)| *t == tick) { return; }
        while self.points.front().is_some_and(|(t, _)| (tick - t) as f64 > rate * 8.0) {
            self.points.pop_front();
        }
        self.points.push_back((tick, speed));
    }

    fn draw(&mut self, ui: &Ui, w: f32, fresh: bool) {
        use crate::ui::kit::{plot::{Plot, Point}, words};
        let paused = self.frozen.is_some();
        let mut freeze = false;
        let mut clear = false;
        bar::action_group_spaced(ui, bar::NEXT, |row| {
            freeze = row.show(Button::new("trace-hold", if paused { "Resume" } else { "Freeze" }, "Hold this trace for inspection while driving continues")
                .off(self.points.is_empty().then_some("Waiting for a vehicle speed sample")));
            clear = row.show(Button::new("trace-clear", "Clear", "Forget the last eight seconds of readings"));
            row.show(Button::new("trial-follow", "Follow", "Look back at the driver").off(Some("The game has no front-left trial camera")));
            row.show(Button::new("trial-contact", "Contacts", "Show the contact points").off(Some("The game does not report wheel contacts")));
        });
        if clear { *self = Self::default(); return; }
        if freeze {
            self.frozen = if paused { None } else { Some((self.points.iter().copied().collect(), self.points.len().saturating_sub(1))) };
        }
        let (samples, picked) = if let Some((v, i)) = self.frozen.as_ref() {
            (v.as_slice(), *i)
        } else {
            let last = self.points.len().saturating_sub(1);
            (&*self.points.make_contiguous(), last)
        };
        let Some(&(tick, speed)) = samples.get(picked) else {
            words::wrapped(ui, "Waiting for speed from the vehicle. RPM, steering and wheel contacts are unavailable.");
            return;
        };
        let kmh = |speed: f32| speed * 3.048 * 3.6;
        if !fresh && self.frozen.is_none() { words::muted(ui, "Waiting for a fresh reading"); }
        else { words::body(ui, format!("{:.1} km/h · {:.2} units/s · tick {tick}", kmh(speed), speed)); }
        let end = samples.last().unwrap().0;
        let points: Vec<_> = samples.iter().map(|&(t, s)| Point {
            x: -(((end - t) as f64 / self.rate) as f32), y: kmh(s), marked: false, within: None,
        }).collect();
        if points.len() < 2 { return; }
        let chart = Plot {
            id: "trial-speed", name: "Speed", does: "Freeze the trace and pick a tick with the pointer or arrows",
            points: &points, others: &[], level: None, ends: None,
            value: &|v| format!("{v:.1}"), said: &|i| format!("Tick {} · {:.1} km/h", samples[i].0, points[i].y),
            feet: ["Earlier", "Latest"],
        };
        let hit = chart.show(ui, [w, size::LEVEL_PICTURE], Some(picked));
        if let Some(i) = hit.picked {
            self.frozen = Some((samples.to_vec(), i));
        }
        if let Some(_menu) = menu::context(ui, "trace-options", &hit.at) {
            if menu::MenuRow::new("trace-unfreeze", "Resume").does("Show the newest speed sample").off(self.frozen.is_none().then_some("Already following the vehicle")).show(ui) {
                self.frozen = None;
            }
            if menu::MenuRow::new("trace-reset", "Clear").does("Discard this speed history").show(ui) { *self = Self::default(); }
        }
    }
}

pub(super) fn draw(
    cx: &mut Cx<'_, '_>,
    kind: Kind,
    id: TagId,
    room: [f32; 2],
    state: &mut TrialUi,
    still: impl FnOnce(&mut Cx<'_, '_>, [f32; 2]),
) {
    let ui = cx.ui;
    let mut dock = Dock::new(ui, Area::here(ui, room));
    let vehicle = cx.app.tags.tag(id).is_some_and(|t| &t.group.0 == b"vehi");
    let id = if vehicle && kind == Kind::Fire {
        let gun = dock.top(size::PANE_TOOLS, |bar| weapon_to_fire(cx, state, bar)).flatten();
        let Some(gun) = gun else {
            waiting(cx, dock, "Choose a weapon to start the firing trial on foot.", still);
            return;
        };
        gun
    } else {
        id
    };
    if state.next == Some(kind) {
        if ui.is_key_pressed(Key::Escape) {
            state.next = None;
        } else if cx.app.pairing.trying.on.is_none() {
            state.next = None;
            state.error = try_it::request(cx.app, Op::Try { kind, tag: id, seat: None }).err();
            state.waiting = state.error.is_none();
        } else {
            crate::perf::keep_drawing("leaving the previous trial");
            waiting(cx, dock, "Leaving the previous trial. Escape cancels the next one.", still);
            return;
        }
    }

    let active = cx.app.pairing.trying.on == Some((kind, id));
    let waits = try_it::waits(cx.app, kind, id);
    if active {
        cx.app.pairing.trying.seen();
    }
    let pending = active || waits;
    if state.waiting && !pending && let Some(why) = &cx.app.pairing.start_failure {
        state.error = Some(why.clone());
    }
    state.waiting = waits && !active;
    let leaving = active && cx.app.pairing.trying.leaving;
    let live = active && cx.app.pairing.trying.live;
    if kind == Kind::Drive && active && room[1] >= size::RIGHT.0 {
        let view = &cx.app.pairing.trying;
        if let (Some(thing), Some(sample)) = (&view.thing, view.speed) {
            state.trace.push(thing, sample);
        }
        let readings = dock.cut(Edge::Bottom, Len::Is(size::LIST_SIDE_MIN));
        readings.scroll(ui, "##drive-readings", |column| {
            column.put(|width| state.trace.draw(ui, width, view.speed.is_some()));
        });
    } else if !active {
        state.trace = Trace::default();
    }

    let bar = dock.cut(Edge::Top, Len::Is(size::PANE_TOOLS));
    let status = dock.cut(Edge::Bottom, Len::Is(size::row()));
    let drive = (kind == Kind::Drive && !pending).then(|| {
        dock.cut(Edge::Bottom, Len::Is(size::TOOL + space::GROUP)).pad(Pad::sides(space::EDGE, 0.0))
    });
    let body = dock.rest();
    let docked = cx.app.game_window.feeds(Surface::Panel);
    let cancel = pending && !leaving && escape(cx, docked);
    let (frame, picture_error) = if pending && !leaving && !body.is_empty() {
        crate::perf::keep_drawing("tag trial picture");
        match picture(cx, body.size(), live) {
            Ok(frame) => (frame, None),
            Err(why) => (None, Some(why)),
        }
    } else {
        (None, None)
    };

    let (mut op, off, damage) = if let Some(frame) = frame {
        let op = bar.draw(ui, |bar| tools(ui, cx.app, kind, bar.width())).flatten();
        let input = docked && !cancel && !matches!(&op, Some(Op::Stop)) && cx.app.pairing.trying.busy.is_none();
        body.draw(ui, |body| game(cx, body, frame, input));
        (op, None, None)
    } else {
        offline(cx, kind, id, bar, body, pending, leaving, live, state, still)
    };
    if let Some(foot) = drive {
        let button = launch_button(kind).tone(Tone::Link);
        foot.stick(Stick::Top, [foot.width(), size::TOOL]).draw(ui, |chip| {
            bar::glass(ui, chip.size());
            let inside = chip.pad(Pad::sides(space::WORD, 0.0));
            inside.stick(Stick::Right, [button.natural(ui), size::button()]).draw(ui, |cell| {
                if button.width(cell.width()).off(off.as_deref()).show(ui) {
                    op = Some(Op::Try { kind, tag: id, seat: None });
                }
            });
        });
    }

    if let Some(op) = if cancel { Some(Op::Stop) } else { op } {
        if matches!(&op, Op::Again | Op::Stop | Op::Try { .. }) { state.trace = Trace::default(); }
        let starts = matches!(&op, Op::Try { .. });
        state.error = try_it::request(cx.app, op).err();
        state.waiting = starts && state.error.is_none();
        if state.waiting {
            crate::perf::keep_drawing("tag trial starts");
        }
    }

    let view = &cx.app.pairing.trying;
    let why = if active {
        view.why.as_deref()
    } else if pending || state.waiting {
        None
    } else {
        view.ended(kind, id)
    };
    let failure = state.error.as_deref().or(why);
    let restarting = if active { view.restart.as_deref() } else { None };
    let (level, words) = if let Some(why) = failure.or(picture_error.as_deref()) {
        (Level::Error, why)
    } else if let Some(why) = off.as_deref() {
        (Level::Info, why)
    } else if let Some(why) = restarting {
        (Level::Info, why)
    } else if leaving {
        (Level::Info, "Putting the trial away")
    } else if waits || state.waiting {
        (Level::Info, need::waiting(cx.app).map_or("Starting the game", Need::reason))
    } else if active {
        let words = if let Some(busy) = view.busy {
            busy
        } else if frame.is_none() {
            "Waiting for the trial's first game picture"
        } else if !docked {
            "Playing in the Game window"
        } else if cx.app.pairing.input.captured() {
            "Escape ends the trial"
        } else {
            "Click or press Return for game controls or a controller"
        };
        (Level::Info, words)
    } else {
        (Level::Info, damage.as_deref().unwrap_or(""))
    };
    let detail = words;
    let words = if matches!(level, Level::Error) { "Trial unavailable. Hover for details." } else { words };
    if !words.is_empty() {
        status.pad(Pad::sides(space::ICON, 0.0)).draw(ui, |line| {
            feedback::message(ui, level, words, line.width());
            ui.set_item_tooltip(detail);
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn offline(
    cx: &mut Cx<'_, '_>, kind: Kind, id: TagId, bar: Area, body: Area,
    pending: bool, leaving: bool, live: bool, state: &mut TrialUi,
    still: impl FnOnce(&mut Cx<'_, '_>, [f32; 2]),
) -> (Option<Op>, Option<String>, Option<String>) {
    let ui = cx.ui;
    let mut op = None;
    let mut off = None;
    let mut damage = None;
    let hurt = (kind == Kind::Damage).then(|| cx.app.model_hurt(id));
    let mut blow = None;
    let mut mend = false;
    bar.draw(ui, |bar| {
        let mut tools = Dock::new(ui, bar.pad(Pad::sides(space::ICON, 0.0)));
        if let Some(hurt) = &hurt {
            tools.gap(space::ICON);
            tools.right(Len::Is(2.0 * size::TOOL + bar::NEXT), |cell| {
                let cell = cell.stick(Stick::Centre, [cell.width(), size::TOOL]);
                cell.draw(ui, |_| {
                    (blow, mend) = damage_tools(ui, hurt.as_ref().err().map(String::as_str), hurt.as_ref().is_ok_and(|(_, hurt)| hurt.is_new()));
                });
            });
            tools.gap(0.0);
        }
        if pending {
            let (words, does) = if live { ("Get out", "Ends the trial") } else { ("Cancel", "Cancels this trial") };
            let stop = Button::new("tag-try-stop", words, does)
                .key(Bound::Own("Esc"))
                .off(leaving.then_some("The trial is being put away"));
            tools.left(Len::Is(stop.natural(ui)), |cell| {
                cell.stick(Stick::Left, [cell.width(), size::button()]).draw(ui, |_| {
                    if stop.show(ui) {
                        op = Some(Op::Stop);
                    }
                });
            });
        } else {
            let button = launch_button(kind);
            let launch = (kind != Kind::Drive).then(|| {
                tools.gap(space::ICON);
                tools.cut(Edge::Right, Len::Is(button.natural(ui)))
            });
            tools.fill(|cell| location(ui, cx.app, &mut state.error, cell));
            off = try_it::off(cx.app, kind, id);
            if let Some(cell) = launch {
                cell.draw(ui, |cell| {
                    cell.stick(Stick::Right, [cell.width(), size::button()]).draw(ui, |cell| {
                        if button.width(cell.width()).off(off.as_deref()).show(ui) {
                            op = Some(Op::Try { kind, tag: id, seat: None });
                        }
                    });
                });
            }
        }
    });
    body.draw(ui, |body| {
        if let Some(hurt) = hurt {
            damage = Some(hurting(cx, id, body, hurt, blow, mend));
        } else {
            still(cx, body.size());
        }
    });
    (op, off, damage)
}

fn weapon_to_fire(cx: &mut Cx<'_, '_>, state: &mut TrialUi, bar: Area) -> Option<TagId> {
    let ui = cx.ui;
    let weapons: Vec<_> = cx.app.tags.tags().iter().filter(|t| &t.group.0 == b"weap").map(|t| (t.id, tag_tree::leaf(&t.name))).collect();
    let names: Vec<_> = weapons.iter().map(|(_, name)| *name).collect();
    let selected = state.gun.and_then(|id| weapons.iter().position(|(tag, _)| *tag == id));
    let tip = Tip::new("Weapon to fire", "Choose a weapon from this level. You leave the vehicle before firing");
    let off = cx.app.pairing.trying.on.is_some().then_some("Leave the current trial first");
    let field = bar.pad(Pad::sides(space::ICON, 0.0));
    field.stick(Stick::Left, [field.width(), size::field()]).draw(ui, |cell| {
        if let Some(n) = Combo::new("trial-gun", tip, selected.map_or("Choose a weapon", |i| names[i]), cell.width())
            .off(off.or(names.is_empty().then_some("This level has no weapons"))).choose(ui, &names, selected.unwrap_or(names.len())) {
            state.gun = Some(weapons[n].0);
        }
    });
    state.gun.filter(|tag| weapons.iter().any(|(t, _)| tag == t))
}

fn waiting(cx: &mut Cx<'_, '_>, mut dock: Dock<'_>, words: &str, still: impl FnOnce(&mut Cx<'_, '_>, [f32; 2])) {
    let ui = cx.ui;
    dock.top(size::WAVE_TRACK, |line| {
        line.pad(Pad::all(space::ICON)).draw(ui, |line| {
            crate::ui::kit::words::paragraph(ui, words, crate::theme::TEXT, line.width());
        });
    });
    dock.fill(|body| still(cx, body.size()));
}

#[cfg(test)]
mod trace_tests {
    use super::*;
    #[test]
    fn history_uses_simulation_time_and_the_current_subject_only() {
        let mut trace = Trace::default();
        for tick in 0..=300 {
            trace.push("a", (1, tick, 30.0, 2.0));
            trace.push("a", (1, tick, 30.0, 2.0));
        }
        assert_eq!(trace.points.front().unwrap().0, 60);
        assert_eq!(trace.points.len(), 241);
        trace.push("b", (1, 301, 30.0, 3.0));
        assert_eq!(trace.points.len(), 1);
        trace.push("b", (2, 1, 60.0, 4.0));
        assert_eq!(trace.points.front(), Some(&(1, 4.0)));
    }
}

fn escape(cx: &Cx<'_, '_>, docked: bool) -> bool {
    let ui = cx.ui;
    if !(cx.focused || (docked && cx.app.pairing.input.captured()))
        || cx.studio.popup_was_open
        || ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP)
        || interact::text_active(ui)
    {
        return false;
    }
    // SAFETY: this is the UI thread's context. The shell can own the same
    // press to return focus to the document before the pane is drawn.
    unsafe {
        let key = &*sys::igGetKeyData_Key(Key::Escape as sys::ImGuiKey);
        key.Down && key.DownDuration == 0.0
    }
}

fn launch_button(kind: Kind) -> Button<'static> {
    let (words, does) = match kind {
        Kind::Drive => ("Drive it", "Drive this vehicle in the game"),
        Kind::Fire => ("Try it", "Fire this weapon or try its shot in the game"),
        Kind::Damage => ("Try it", "Shoot at this object in the game"),
    };
    Button::new("tag-try-launch", words, does).tone(Tone::Primary)
}

fn location(ui: &Ui, app: &mut App, error: &mut Option<String>, area: Area) {
    let places = ["Range", "Open level"];
    let on = match app.pairing.trial_options.place { Place::Range => 0, Place::Level => 1 };
    let tip = Tip::new("Test location", "Choose the grid range or the level open in Studio");
    let mut dock = Dock::new(ui, area);
    dock.gap(bar::NEXT);
    dock.left(Len::Is(size::COMBO_MIN), |cell| {
        cell.stick(Stick::Left, [cell.width(), size::field()]).draw(ui, |field| {
            if let Some(n) = Combo::new("tag-try-place", tip, places[on], field.width()).choose(ui, &places, on) {
                app.pairing.trial_options.place = [Place::Range, Place::Level][n];
                *error = None;
            }
        });
    });
    if app.pairing.trial_options.place == Place::Range {
        dock.left(Len::Is(size::TOOL), |cell| {
            cell.stick(Stick::Left, [cell.width(), size::TOOL]).draw(ui, |_| {
                const OPTIONS: &str = "##tag-range-options";
                if Tool::new("tag-try-options", Icon::More, "Range options", "Change the look of the range").show(ui) {
                    menu::open_below(ui, OPTIONS, false);
                }
                if let Some(_popup) = menu::popup(ui, OPTIONS) {
                    let tip = Tip::new("Ground and Chief effects", "At launch, light the grid and use simulator armour. Reduced motion keeps the glow without rings");
                    if toggle(ui, "tag-range-effects", &tip, &mut app.pairing.trial_options.effects, false, None) {
                        *error = None;
                    }
                }
            });
        });
    }
}

/// Keep the stream and resize request going while the offline preview is up.
fn picture(cx: &mut Cx<'_, '_>, room: [f32; 2], live: bool) -> Result<Option<(TextureId, [f32; 2])>, String> {
    let now = Instant::now();
    let scale = cx.ui.io().display_framebuffer_scale();
    cx.app.pairing.pane.want(Some([0, 1].map(|i| (room[i] * scale[i]).round() as u32)), now);
    let Some(picture) = cx.app.pairing.picture.as_mut() else { return Ok(None) };
    picture.show(now);
    picture.poll(now);
    match picture.state(now) {
        State::Failed(why) => return Err(why),
        State::Closed if live => return Err("The game's picture closed".to_owned()),
        State::Closed | State::Connecting => return Ok(None),
        State::Open | State::Stalled => {}
    }
    if !live {
        return Ok(None);
    }
    let Some(frame) = picture.frame() else { return Ok(None) };
    let shape = pane_size::letterbox(room, [frame.width, frame.height]);
    let texture = cx.studio.play.game_view.upload(picture, cx.gpu);
    Ok(texture.map(|texture| (texture, shape)))
}

/// Only interpret the picture against the very map its handles belong to.
pub(in crate::ui::screens) fn targets(app: &App, tag: Option<TagId>) -> Option<(u64, Vec<u32>)> {
    let sample = app.pairing.shown.as_ref()?;
    if sample.stale || !app.pairing.matches_sample(app, sample) || app.browsing().is_some() {
        return None;
    }
    let ids = sample.objects.iter().filter(|o| tag.is_some() && o.tag == tag.map(|t| t.0)).map(|o| o.id).collect();
    Some((sample.epoch, ids))
}

pub(in crate::ui::screens) fn offer_play(cx: &mut Cx<'_, '_>) {
    use crate::play::pair::Request;
    let off = Request::Play.refusal(&cx.studio.play.play.displayed_link(cx.app));
    let tip = "Use Play to build and reload the level with pending edits when needed";
    if Button::new("effect-reload", "Play level", tip).off(off).show(cx.ui) {
        cx.studio.play.play.request(Request::Play);
    }
}

/// A ray into the level, never a guess about a moving object's depth.
pub(in crate::ui::screens) fn level_point(cx: &mut Cx<'_, '_>, room: [f32; 2], pick: bool)
    -> Result<Option<[[f32; 3]; 2]>, &'static str> {
    use scenario_edit::geometry::{Ray, add, cross, normalize, scale};
    let Some((texture, shape)) = picture(cx, room, true).map_err(|_| "The game picture closed. Reconnect the game")? else {
        return Err("Waiting for a picture from the game");
    };
    let ui = cx.ui;
    let screen = Area::here(ui, room).stick(Stick::Centre, shape);
    let tip = Tip::new("Running game", if pick {
        "Click the level or press Enter for the centre. Moving objects are ignored"
    } else { "Choose an object and marker above" });
    let stage = Stage { id: "effect-game", tip, picture: Some(texture), icon: Icon::Play, words: "", busy: false };
    let Some(hit) = screen.draw(ui, |screen| stage.show_as(ui, screen.size(), &[], None)) else { return Ok(None) };
    let Some([u, v]) = hit.at.or_else(|| hit.touch.key(ui, Key::Enter).then_some([0.5; 2])).filter(|_| pick) else {
        return Ok(None);
    };
    let camera = cx.app.pairing.picture.as_ref().and_then(|p| p.frame()).and_then(|f| f.camera)
        .ok_or("This picture has no camera. Choose a marker instead")?;
    let right = normalize(cross(camera.forward, camera.up));
    let up = cross(right, camera.forward);
    let half = (camera.fov * 0.5).tan();
    let shift = add(scale(right, (2.0 * u - 1.0) * half * shape[0] / shape[1].max(1.0)), scale(up, (1.0 - 2.0 * v) * half));
    let ray = Ray { origin: camera.position, dir: normalize(add(camera.forward, shift)) };
    let surface = crate::viewport::placing::surface_hit(cx.app.session.world().0, &ray)
        .ok_or("No level surface here. Try a wall or the ground")?;
    Ok(Some([surface.point, surface.normal]))
}

fn game(cx: &mut Cx<'_, '_>, area: Area, (texture, shape): (TextureId, [f32; 2]), input: bool) {
    let ui = cx.ui;
    let screen = area.stick(Stick::Centre, shape);
    let at = screen.corners().0;
    let tip = Tip::new("The running game", "Click to play with the keyboard, mouse or controller. Escape ends the trial");
    let stage = Stage { id: "tag-try-game", tip, picture: Some(texture), icon: Icon::Play, words: "", busy: false };
    let Some(hit) = screen.draw(ui, |screen| stage.show_as(ui, screen.size(), &[], None)) else { return };
    let view = &cx.app.pairing.trying;
    let speed = view.speed.map(|(_, _, _, speed)| format!("{speed:.1} speed"));
    let vitality = view.vitality.map(|[body, shield]| {
        let percent = |fraction: f32| fraction.clamp(0.0, 1.0) * 100.0;
        (format!("Body {:.0}%", percent(body)), format!("Shield {:.0}%", percent(shield)))
    });
    let facts = match (speed, vitality) {
        (Some(speed), Some((body, shield))) => Some((speed, format!("{body}   {shield}"))),
        (Some(speed), None) => Some((speed, String::new())),
        (None, vitality) => vitality,
    };
    if let Some((name, facts)) = facts {
        let inset = screen.pad(Pad::all(space::EDGE));
        inset.stick(Stick::BottomLeft, [inset.width(), size::TOOL]).draw(ui, |chip| {
            let ([left, _], [_, bottom]) = chip.corners();
            bar::facts(ui, [left, bottom], chip.width(), &name, &facts);
        });
    }
    if input {
        if cx.app.pairing.input.captured() {
            game_view::play_input(ui, cx.app, hit.touch.hovered, at, screen.size());
        } else if hit.touch.key(ui, Key::Enter) || (hit.touch.hovered && ui.is_mouse_clicked(MouseButton::Left)) {
            cx.app.pairing.input.request_capture();
        }
    }
}

fn tools(ui: &Ui, app: &App, kind: Kind, width: f32) -> Option<Op> {
    let view = &app.pairing.trying;
    let off = view.busy.map(|_| "Wait until it is ready");
    let choice = kind != Kind::Drive || view.seats.len() > 1;
    let choice_width = if choice { size::COMBO_MIN } else { 0.0 };
    let mut op = None;
    bar::pane_bar(ui, "tag-try-live-more", width, choice_width, |end, room| {
        match end {
            bar::End::Left => {
                let stop = Button::new("tag-try-stop", "Get out", "Ends the trial").key(Bound::Own("Esc"));
                if bar::centred(ui, size::button(), || stop.show(ui)) {
                    op = Some(Op::Stop);
                }
                bar::next(ui);
                if Tool::new("tag-try-again", Icon::Refresh, "Start over", "A new one, at the start").off(off).show(ui) {
                    op = Some(Op::Again);
                }
                if kind == Kind::Drive {
                    bar::next(ui);
                    if Tool::new("tag-try-upright", Icon::Rotate, "Upright", "Turns it back on its wheels").off(off).show(ui) {
                        op = Some(Op::Upright);
                    }
                    let flat = off.or((!view.stage).then_some("There was no room for the stage here"));
                    for (id, icon, name, does, part, off) in [
                        ("tag-try-ramp", Icon::Ramp, "Ramp", "Puts it before the ramp, 30 degrees and open at its end", Part::Ramp, flat),
                        ("tag-try-slope", Icon::Raise, "Slope", "Puts it on the slope, 15 degrees", Part::Slope, flat),
                        ("tag-try-drop", Icon::Drop, "Drop", "Puts it over a drop", Part::Drop, off),
                    ] {
                        bar::next(ui);
                        if Tool::new(id, icon, name, does).off(off).show(ui) {
                            op = Some(Op::Go(part));
                        }
                    }
                }
            }
            bar::End::Right if choice && kind == Kind::Drive => {
                let names: Vec<_> = view.seats.iter().map(String::as_str).collect();
                let on = view.seat.as_deref().and_then(|s| names.iter().position(|n| *n == s)).unwrap_or(0);
                let tip = Tip::new("Seat", "Where you sit in it");
                if let Some(n) = Combo::new("tag-try-seat", tip, names[on], room).bar().off(off).choose(ui, &names, on) {
                    op = Some(Op::Seat(names[n].to_owned()));
                }
            }
            bar::End::Right if choice => {
                let weapons: Vec<_> = app.tags.tags().iter().filter(|t| &t.group.0 == b"weap").map(|t| (t.id, tag_tree::leaf(&t.name))).collect();
                let names: Vec<_> = weapons.iter().map(|(_, name)| *name).collect();
                let on = view.holds.and_then(|id| weapons.iter().position(|(w, _)| *w == id));
                let tip = Tip::new("Weapon", "What is in your hands");
                let shown = on.map_or("Your own", |n| names[n]);
                if let Some(n) = Combo::new("tag-try-weapon", tip, shown, room).bar().off(off).choose(ui, &names, on.unwrap_or(names.len())) {
                    op = Some(Op::Hold(weapons[n].0));
                }
            }
            bar::End::Right => {}
        }
    });
    op
}

fn damage_tools(ui: &Ui, known: Option<&str>, whole: bool) -> (Option<Blow>, bool) {
    let destroy = Tool::new("tag-try-destroy", Icon::Skull, "Destroy it", "Shows it with nothing left").off(known).show(ui);
    bar::next(ui);
    let mend_off = known.or(whole.then_some("It is as new"));
    let mend = Tool::new("tag-try-mend", Icon::Undo, "Mend it", "Shows it as new").off(mend_off).show(ui);
    (destroy.then_some(Blow::Left(0.0)), mend)
}

/// The offline Damage preview, including its part list, stays put at launch.
fn hurting(cx: &mut Cx<'_, '_>, id: TagId, area: Area, hurt: Result<(Arc<Plan>, Arc<Hurt>), String>, mut blow: Option<Blow>, mend: bool) -> String {
    let ui = cx.ui;
    let mut dock = Dock::new(ui, area);
    let list = hurt.as_ref().ok().filter(|(plan, _)| !plan.parts.is_empty()).map(|(plan, hurt)| {
        let list = dock.cut(Edge::Bottom, Len::Part { share: 0.4, least: size::row(), most: plan.parts.len() as f32 * size::row() });
        (list, plan, hurt)
    });
    dock.fill(|stage| model(cx, id, stage.size()));
    if let Some((list, plan, hurt)) = list {
        list.scroll(ui, "##tag-try-parts", |column| {
            for (n, part) in plan.parts.iter().enumerate() {
                column.put(|width| {
                    let section = part.section.and_then(|s| plan.sections.get(s));
                    let off = section.is_none().then_some("Nothing hits it: its damage is the whole's");
                    let state = hurt.state(&part.name);
                    let row = format!("tag-try-part-{n}");
                    let row = Row::new(&row, &part.name).list().note(state.label()).does("A click hurts it until its next state shows").off(off);
                    if row.show_width(ui, width).clicked
                        && let Some(section) = section
                    {
                        blow = Some(Blow::Hit { section: part.section, damage: plan.points(section).max(1.0) });
                    }
                });
            }
        });
    }
    if mend {
        cx.app.model_mend(id);
    }
    if let Some(blow) = blow
        && let Err(why) = cx.app.model_blow(id, blow, 1)
    {
        cx.app.error(why);
    }
    match &hurt {
        Err(why) => why.clone(),
        Ok((_, hurt)) if hurt.destroyed => "Destroyed".to_owned(),
        Ok((_, hurt)) if hurt.dead => "Dead".to_owned(),
        Ok((_, hurt)) => format!("{:.0}% left", hurt.whole * 100.0),
    }
}
