//! The Preview pane's **Drive**, **Fire** and **Damage** tabs
//! (docs/apps/studio/design/tags.md, "Trying it in the game"). The offline
//! preview stays in place until the trial has a fresh game picture.

use std::time::Instant;

use dear_imgui_rs::{Key, MouseButton, PopupQueryFlags, TextureId, Ui, sys};
use map::TagId;

use super::preview::model;
use crate::app::game_window::Surface;
use crate::app::model_damage::hit::Blow;
use crate::app::{App, tag_tree};
use crate::play::need::{self, Need};
use crate::play::pane_size;
use crate::play::picture::State;
use crate::play::try_it::{self, Kind, Op, Part, Place};
use crate::ui::{game_view, interact};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool, toggle};
use crate::ui::kit::{menu, pane};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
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
    from: u64,
}

fn kmh(speed: f32) -> f32 {
    speed * 3.048 * 3.6
}

impl Trace {
    fn push(&mut self, thing: &str, (epoch, tick, rate, speed): (u64, u64, f64, f32)) {
        if self.subject.as_ref().is_none_or(|(e, id)| *e != epoch || id != thing)
            || self.points.back().is_some_and(|(t, _)| *t > tick) || rate != self.rate {
            *self = Self { subject: Some((epoch, thing.into())), rate, from: tick, ..Self::default() };
        }
        if self.points.back().is_some_and(|(t, _)| *t == tick) { return; }
        while self.points.front().is_some_and(|(t, _)| (tick - t) as f64 > rate * 8.0) {
            self.points.pop_front();
        }
        self.points.push_back((tick, speed));
    }

    fn draw(&mut self, ui: &Ui, area: Area, fresh: bool, telemetry: Option<try_it::DriveTelemetry>) {
        use crate::ui::kit::plot::{Plot, Point};
        let mut dock = Dock::new(ui, area);
        dock.top(size::PANE_TITLE, |title| {
            let _ = pane::Title {
                id: "drive-readings-title", words: "While driving", focused: ui.is_window_focused(), pin: pane::Pin::None,
                menu: false, closes: false, moves: false, fills: false, key: Bound::None,
            }.show(ui, title.width());
        });
        let paused = self.frozen.is_some();
        let elapsed = self.frozen.as_ref().and_then(|(samples, picked)| samples.get(*picked))
            .or_else(|| self.points.back())
            .map(|(tick, _)| format!("{:.2} s", (tick - self.from) as f64 / self.rate));
        let right = elapsed.as_ref().map_or(0.0, |time| ui.calc_text_size(time)[0].ceil());
        let mut freeze = false;
        let mut clear = false;
        dock.top(size::PANE_TOOLS, |head| bar::pane_tools(ui, head.width(), right, |end| match end {
            bar::End::Left => {
                let (icon, label) = if paused { (Icon::Play, "Resume") } else { (Icon::Pause, "Freeze") };
                let hold = Button::new("trace-hold", label, "Hold this trace for inspection while driving continues").icon(icon)
                    .off(self.points.is_empty().then_some("Waiting for a vehicle speed sample"));
                freeze = bar::centred(ui, size::button(), || hold.show(ui));
                bar::next(ui);
                let reset = Button::new("trace-clear", "Clear", "Forget the last eight seconds of readings").icon(Icon::Refresh);
                clear = bar::centred(ui, size::button(), || reset.show(ui));
                bar::gap(ui);
                bar::said(ui, "Last 8 s");
            }
            bar::End::Right => {
                if let Some(time) = &elapsed {
                    bar::said(ui, time);
                }
            }
        }));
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
        let Some(&(_, speed)) = samples.get(picked) else {
            dock.top(size::row(), |row| feedback::message(ui, Level::Info, "Waiting for speed from the vehicle", row.width()));
            return;
        };
        let reading = if fresh || paused { format!("{:.0} km/h", kmh(speed)) } else { "Waiting for a fresh reading".into() };
        let end = samples.last().unwrap().0;
        let points: Vec<_> = samples.iter().map(|&(t, s)| Point {
            x: -(((end - t) as f64 / self.rate) as f32), y: kmh(s), marked: false, within: None,
        }).collect();
        let mut legend = vec![("Speed", reading)];
        if let Some(telemetry) = telemetry {
            let degrees = telemetry.steering_degrees;
            let turn = match degrees.cmp(&0) {
                std::cmp::Ordering::Less => format!("{}° left", degrees.unsigned_abs()),
                std::cmp::Ordering::Greater => format!("{degrees}° right"),
                std::cmp::Ordering::Equal => "Straight".into(),
            };
            let down = telemetry.wheels_down.into_iter().filter(|down| *down).count();
            legend.extend([
                ("Engine", format!("{} rpm", telemetry.rpm)),
                ("Steering", turn),
                ("Wheels down", format!("{down} of {}", telemetry.wheels_down.len())),
            ]);
        }
        let height = size::DIALOG_FOOT.max(legend.len() as f32 * size::row()) + size::row();
        let Some(readout) = dock.top(height, |area| {
            let mut row = Dock::new(ui, area);
            row.left(Len::Part { share: 0.25, least: size::LABEL_W, most: size::FORM_LABEL_W }, |cell| {
                let mut readings = Dock::new(ui, cell);
                for (i, (name, value)) in legend.iter().enumerate() {
                    readings.top(size::row(), |line| {
                        let ink = [t::ACCENT[0], t::ACCENT[1], t::ACCENT[2]];
                        Row::new(&format!("trial-reading-{i}"), name).list().swatch(ink).note(value)
                            .show_width(ui, line.width());
                    });
                }
            });
            row.rest()
        }) else { return };
        if points.len() < 2 { return }
        let age = -points[0].x;
        let first = if age.fract() == 0.0 { format!("{age:.0} s ago") } else { format!("{age:.1} s ago") };
        let chart = Plot {
            id: "trial-speed", name: "Speed", does: "Freeze the trace and pick a tick with the pointer or arrows",
            points: &points, others: &[], level: None, ends: None,
            value: &|v| format!("{v:.1}"), said: &|i| format!("Tick {} · {:.1} km/h · {:.2} units/s", samples[i].0, points[i].y, samples[i].1),
            feet: [&first, if paused { "Held" } else { "Live" }],
        };
        let following = self.frozen.is_none();
        let Some((picked, resume, clear)) = readout.draw(ui, |plot| {
            let hit = chart.show(ui, plot.size(), Some(picked));
            let mut resume = false;
            let mut clear = false;
            if let Some(_menu) = menu::context(ui, "trace-options", &hit.at) {
                resume = menu::MenuRow::new("trace-unfreeze", "Resume").does("Show the newest speed sample")
                    .off((following && hit.picked.is_none()).then_some("Already following the vehicle")).show(ui);
                clear = menu::MenuRow::new("trace-reset", "Clear").does("Discard this speed history").show(ui);
                menu::MenuRow::new("trial-follow", "Follow").does("Look back at the driver").off(Some("The game has no front-left trial camera")).show(ui);
                menu::MenuRow::new("trial-contact", "Contacts").does("Show the contact points").off(Some("The game does not report wheel contacts")).show(ui);
            }
            (hit.picked, resume, clear)
        }) else { return };
        if clear {
            *self = Self::default();
        } else if resume {
            self.frozen = None;
        } else if let Some(i) = picked {
            self.frozen = Some((samples.to_vec(), i));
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
    Area::here(ui, room).draw(ui, |area| trial(cx, kind, id, area, state, still));
}

fn trial(
    cx: &mut Cx<'_, '_>,
    kind: Kind,
    id: TagId,
    area: Area,
    state: &mut TrialUi,
    still: impl FnOnce(&mut Cx<'_, '_>, [f32; 2]),
) {
    let ui = cx.ui;
    let mut dock = Dock::new(ui, area);
    let vehicle = cx.app.tags.tag(id).is_some_and(|t| &t.group.0 == b"vehi");
    let id = if vehicle && kind == Kind::Fire {
        let gun = dock.top(size::PANE_TOOLS, |row| weapon_to_fire(ui, cx.app, state, row.width())).flatten();
        let Some(gun) = gun else {
            trial_wait(cx, dock, "Choose a weapon to start the firing trial on foot.", still);
            return;
        };
        gun
    } else { id };
    if state.next == Some(kind) {
        if ui.is_key_pressed(Key::Escape) {
            state.next = None;
        } else if cx.app.pairing.trying.on.is_none() {
            state.next = None;
            state.error = try_it::request(cx.app, Op::Try { kind, tag: id, seat: None }).err();
            state.waiting = state.error.is_none();
        } else {
            crate::perf::keep_drawing("leaving the previous trial");
            trial_wait(cx, dock, "Leaving the previous trial. Escape cancels the next one.", still);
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
    let readings = if kind == Kind::Drive && active && area.height() >= size::RIGHT.0 {
        let view = &cx.app.pairing.trying;
        if let (Some(thing), Some(sample)) = (&view.thing, view.speed) { state.trace.push(thing, sample); }
        Some(dock.cut(Edge::Bottom, Len::Part { share: 0.5, least: size::LIST_SIDE_MIN, most: size::RIGHT.0 }))
    } else {
        if !active {
            state.trace = Trace::default();
        }
        None
    };
    let head = dock.cut(Edge::Top, Len::Is(size::PANE_TOOLS));
    let foot = dock.cut(Edge::Bottom, Len::Is(size::row()));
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

    let (op, off, damage) = if let Some(frame) = frame {
        let op = head.draw(ui, |head| if kind == Kind::Drive { drive_tools(ui, cx.app, head.width()) } else { tools(ui, cx.app, head) }).flatten();
        let input = docked && !cancel && !matches!(&op, Some(Op::Stop)) && cx.app.pairing.trying.busy.is_none();
        game(cx, body, frame, kind, input);
        (op, None, None)
    } else {
        let mut toolbar = Dock::new(ui, head.pad(Pad::sides(space::icon(), 0.0)));
        let damage_tools = (kind == Kind::Damage).then(|| toolbar.gap(bar::NEXT)
            .cut(Edge::Right, Len::Is(2.0 * size::TOOL + bar::NEXT)));
        let (op, off) = toolbar.fill(|area| {
            if pending {
                (stop_trial(ui, area, live, leaving), None)
            } else {
                launch(ui, cx.app, kind, id, area, &mut state.error)
            }
        }).unwrap_or_default();
        let damage = if let Some(damage_tools) = damage_tools {
            Some(hurting(cx, id, damage_tools, body))
        } else {
            body.draw(ui, |body| still(cx, body.size()));
            None
        };
        (op, off, damage)
    };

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
            if kind == Kind::Drive && view.place == Place::Range {
                "Driving in the range. Escape ends the trial and returns to the level."
            } else {
                "Escape ends the trial"
            }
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
        foot.pad(Pad::sides(space::icon(), 0.0)).draw(ui, |row| {
            feedback::message(ui, level, words, row.width());
            ui.set_item_tooltip(detail);
        });
    }
    if let Some(readings) = readings {
        let fresh = view.speed.is_some();
        readings.paint(t::PANE).scroll(ui, "##drive-readings", |column| {
            column.put(|width| state.trace.draw(ui, Area::here(ui, [width, readings.height()]), fresh, view.drive));
        });
    }
}

fn weapon_to_fire(ui: &Ui, app: &App, state: &mut TrialUi, width: f32) -> Option<TagId> {
    let weapons: Vec<_> = app.tags.tags().iter().filter(|t| &t.group.0 == b"weap").map(|t| (t.id, tag_tree::leaf(&t.name))).collect();
    let names: Vec<_> = weapons.iter().map(|(_, name)| *name).collect();
    let selected = state.gun.and_then(|id| weapons.iter().position(|(tag, _)| *tag == id));
    let tip = Tip::new("Weapon to fire", "Choose a weapon from this level. You leave the vehicle before firing");
    let off = app.pairing.trying.on.is_some().then_some("Leave the current trial first");
    if let Some(n) = Combo::new("trial-gun", tip, selected.map_or("Choose a weapon", |i| names[i]), width)
        .off(off.or(names.is_empty().then_some("This level has no weapons"))).choose(ui, &names, selected.unwrap_or(names.len())) {
        state.gun = Some(weapons[n].0);
    }
    state.gun.filter(|tag| weapons.iter().any(|(t, _)| tag == t))
}

fn trial_wait(cx: &mut Cx<'_, '_>, mut dock: Dock<'_>, words: &str, still: impl FnOnce(&mut Cx<'_, '_>, [f32; 2])) {
    dock.top(size::PANE_TOOLS, |row| {
        feedback::message(cx.ui, Level::Info, words, row.width());
        cx.ui.set_item_tooltip(words);
    });
    dock.fill(|body| still(cx, body.size()));
}

fn stop_trial(ui: &Ui, area: Area, live: bool, leaving: bool) -> Option<Op> {
    let (words, does) = if live { ("Get out", "Ends the trial") } else { ("Cancel", "Cancels this trial") };
    let stop = Button::new("tag-try-stop", words, does).key(Bound::Own("Esc")).off(leaving.then_some("The trial is being put away"));
    area.stick(Stick::Left, [stop.natural(ui), size::button()]).draw(ui, |cell| stop.width(cell.width()).show(ui)).unwrap_or(false).then_some(Op::Stop)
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
        assert_eq!(trace.from, 0);
        assert_eq!(trace.points.front().unwrap().0, 60);
        assert_eq!(trace.points.len(), 241);
        trace.push("b", (1, 301, 30.0, 3.0));
        assert_eq!(trace.points.len(), 1);
        trace.push("b", (2, 1, 60.0, 4.0));
        assert_eq!(trace.points.front(), Some(&(1, 4.0)));
        assert_eq!(trace.from, 1);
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

fn launch(
    ui: &Ui,
    app: &mut App,
    kind: Kind,
    id: TagId,
    area: Area,
    error: &mut Option<String>,
) -> (Option<Op>, Option<String>) {
    let places = ["Range", "Open level"];
    let on = match app.pairing.trial_options.place { Place::Range => 0, Place::Level => 1 };
    let words = match kind {
        Kind::Drive => "Drive this vehicle in the game",
        Kind::Fire => "Fire this weapon or try its shot in the game",
        Kind::Damage => "Shoot at this object in the game",
    };
    let button = Button::new("tag-try-launch", "Try it", words).tone(Tone::Primary);
    let tip = Tip::new("Test location", "Choose the grid range or the level open in Studio");
    let has_options = app.pairing.trial_options.place == Place::Range;
    let launch_width = button.natural(ui);
    let preferred = size::dialog_label() + launch_width + bar::NEXT + if has_options { size::TOOL + bar::NEXT } else { 0.0 };
    let mut dock = Dock::new(ui, area.stick(Stick::Left, [preferred, area.height()]));
    dock.gap(bar::NEXT);
    let start = dock.cut(Edge::Right, Len::Is(launch_width));
    let options = has_options.then(|| dock.cut(Edge::Right, Len::Is(size::TOOL)));
    dock.fill(|pick| {
        pick.stick(Stick::Left, [pick.width(), size::TOOL]).draw(ui, |pick| {
            if let Some(n) = Combo::new("tag-try-place", tip, places[on], pick.width()).bar().choose(ui, &places, on) {
                app.pairing.trial_options.place = [Place::Range, Place::Level][n];
                *error = None;
            }
        });
    });
    if let Some(options) = options {
        options.stick(Stick::Centre, [size::TOOL; 2]).draw(ui, |cell| {
            const OPTIONS: &str = "##tag-range-options";
            if Tool::new("tag-try-options", if kind == Kind::Drive { Icon::Settings } else { Icon::More }, "Range options", "Change the look of the range").side(cell.width()).show(ui) {
                menu::open_below(ui, OPTIONS, false);
            }
            if let Some(_popup) = menu::popup(ui, OPTIONS)
                && range_effects(ui, &mut app.pairing.trial_options.effects)
            {
                *error = None;
            }
        });
    }
    let off = try_it::off(app, kind, id);
    let op = start.stick(Stick::Centre, [launch_width, size::button()]).draw(ui, |start| {
        button.width(start.width()).off(off.as_deref()).show(ui)
    }).unwrap_or(false).then_some(Op::Try { kind, tag: id, seat: None });
    (op, off)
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
    let tip = Tip::new("Running game", if pick {
        "Click the level or press Enter for the centre. Moving objects are ignored"
    } else { "Choose an object and marker above" });
    let Some(hit) = Area::here(ui, room).stick(Stick::Centre, shape).draw(ui, |area| {
        Stage { id: "effect-game", tip, picture: Some(texture), icon: Icon::Play, words: "", busy: false }
            .show_as(ui, area.size(), &[], None)
    }) else { return Ok(None) };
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

fn game(cx: &mut Cx<'_, '_>, room: Area, (texture, shape): (TextureId, [f32; 2]), kind: Kind, input: bool) {
    let ui = cx.ui;
    let tip = Tip::new("The running game", "Click to play with the keyboard, mouse or controller. Escape ends the trial");
    room.stick(Stick::Centre, shape).draw(ui, |image| {
        let hit = Stage { id: "tag-try-game", tip, picture: Some(texture), icon: Icon::Play, words: "", busy: false }
            .show_as(ui, image.size(), &[], None);
        game_facts(ui, cx.app, image, kind);
        if input {
            if cx.app.pairing.input.captured() {
                game_view::play_input(ui, cx.app, hit.touch.hovered, image.corners().0, image.size());
            } else if hit.touch.key(ui, Key::Enter) || (hit.touch.hovered && ui.is_mouse_clicked(MouseButton::Left)) {
                cx.app.pairing.input.request_capture();
            }
        }
    });
}

fn game_facts(ui: &Ui, app: &App, image: Area, kind: Kind) {
    let view = &app.pairing.trying;
    let inset = image.pad(Pad::all(space::word()));
    let row = [inset.width(), size::CHIP];
    if kind == Kind::Drive && view.live {
        let place = if view.place == Place::Range { "Range" } else { "Open level" };
        let ground = if view.drive.is_some() && view.place == Place::Range { "Flat ground" } else { "" };
        picture_fact(ui, inset.stick(Stick::TopLeft, row), place, ground);
        let driving = "Driving";
        let badge = ui.calc_text_size(driving)[0].ceil() + 2.0 * space::word();
        let cells = inset.stick(Stick::Bottom, row).columns(&[Len::REST, Len::Is(badge)], space::word());
        if let Some((_, _, _, speed)) = view.speed {
            let facts = view.drive.map(|drive| {
                let suffix = match drive.gear {
                    1 => "st",
                    2 => "nd",
                    3 => "rd",
                    _ => "th",
                };
                let down = drive.wheels_down.into_iter().filter(|down| *down).count();
                format!("{}{suffix} gear  ·  {down} wheels down", drive.gear)
            }).unwrap_or_default();
            picture_fact(ui, cells[0], &format!("{:.0} km/h", kmh(speed)), &facts);
        }
        picture_fact(ui, cells[1], driving, "");
    } else if let Some([body, shield]) = view.vitality {
        let percent = |fraction: f32| fraction.clamp(0.0, 1.0) * 100.0;
        picture_fact(ui, inset.stick(Stick::BottomLeft, row), &format!("Body {:.0}%", percent(body)), &format!("Shield {:.0}%", percent(shield)));
    }
}

fn picture_fact(ui: &Ui, area: Area, name: &str, facts: &str) {
    if area.height() == size::CHIP && area.width() > 2.0 * space::word() {
        let ([left, _], [_, bottom]) = area.corners();
        bar::facts(ui, [left, bottom], area.width(), name, facts);
    }
}

fn range_effects(ui: &Ui, on: &mut bool) -> bool {
    let tip = Tip::new("Ground and Chief effects", "At launch, light the grid and use simulator armour. Reduced motion keeps the glow without rings");
    toggle(ui, "tag-range-effects", &tip, on, false, None)
}

/// The active driving trial keeps its range commands to the left and its exit to the right.
fn drive_tools(ui: &Ui, app: &mut App, width: f32) -> Option<Op> {
    let view = &app.pairing.trying;
    let off = view.busy.map(|_| "Wait until it is ready");
    let range = view.place == Place::Range;
    let effects = &mut app.pairing.trial_options.effects;
    let stop = Button::new("tag-try-stop", "Get out", "Ends the trial").icon(Icon::Stop).key(Bound::Own("Esc"));
    let mut op = None;
    bar::pane_bar(ui, "tag-try-drive-more", width, stop.natural(ui), |end, _| {
        if matches!(end, bar::End::Right) {
            if bar::centred(ui, size::button(), || stop.show(ui)) {
                op = Some(Op::Stop);
            }
            return;
        }
        let places = ["Range", "Open level"];
        let on = usize::from(!range);
        let tip = Tip::new("Test location", "Choose the grid range or the level open in Studio");
        let _ = Combo::new("tag-try-place", tip, places[on], size::dialog_label()).bar()
            .off(Some("End this trial to choose another location")).choose(ui, &places, on);
        const OPTIONS: &str = "##tag-range-options";
        if range || view.seats.len() > 1 {
            bar::next(ui);
            if Tool::new("tag-try-options", Icon::Settings, "Range options", "Change the look of the range or choose another seat").show(ui) {
                menu::open_below(ui, OPTIONS, false);
            }
            if let Some(_popup) = menu::popup(ui, OPTIONS) {
                if range {
                    range_effects(ui, effects);
                    feedback::message(ui, Level::Info, "For the next run", ui.content_region_avail()[0]);
                }
                if view.seats.len() > 1 {
                    let names: Vec<_> = view.seats.iter().map(String::as_str).collect();
                    let on = view.seat.as_deref().and_then(|s| names.iter().position(|n| *n == s)).unwrap_or(0);
                    let tip = Tip::new("Seat", "Where you sit in it");
                    let room = ui.content_region_avail()[0].max(size::TOOL);
                    if let Some(n) = Combo::new("tag-try-seat", tip, names[on], room).off(off).choose(ui, &names, on) {
                        op = Some(Op::Seat(names[n].to_owned()));
                    }
                }
            }
        }
        bar::gap(ui);
        if Tool::new("tag-try-again", Icon::Refresh, "Start over", "A new one, at the start").off(off).show(ui) {
            op = Some(Op::Again);
        }
        let flat = off.or((!view.stage).then_some("There was no room for the stage here"));
        for (id, icon, name, does, command, off) in [
            ("tag-try-upright", Icon::Rotate, "Upright", "Turns it back on its wheels", Op::Upright, off),
            ("tag-try-ramp", Icon::Ramp, "Ramp", "Puts it before the ramp, 30 degrees and open at its end", Op::Go(Part::Ramp), flat),
            ("tag-try-slope", Icon::Raise, "Slope", "Puts it on the slope, 15 degrees", Op::Go(Part::Slope), flat),
            ("tag-try-drop", Icon::Drop, "Drop", "Puts it over a drop", Op::Go(Part::Drop), off),
        ] {
            bar::next(ui);
            if Tool::new(id, icon, name, does).off(off).show(ui) {
                op = Some(command);
            }
        }
    });
    op
}

fn tools(ui: &Ui, app: &App, area: Area) -> Option<Op> {
    let view = &app.pairing.trying;
    let off = view.busy.map(|_| "Wait until it is ready");
    let area = area.pad(Pad::sides(space::icon(), 0.0));
    let stop = Button::new("tag-try-stop", "Get out", "Ends the trial").key(Bound::Own("Esc"));
    let mut dock = Dock::new(ui, area);
    dock.gap(bar::NEXT);
    let mut op = None;
    dock.left(Len::Is(stop.natural(ui)), |cell| {
        if cell.stick(Stick::Left, [cell.width(), size::button()]).draw(ui, |cell| stop.width(cell.width()).show(ui)).unwrap_or(false) {
            op = Some(Op::Stop);
        }
    });
    dock.left(Len::Is(size::TOOL), |cell| {
        if cell.stick(Stick::Centre, [size::TOOL; 2]).draw(ui, |cell| {
            Tool::new("tag-try-again", Icon::Refresh, "Start over", "A new one, at the start").off(off).side(cell.width()).show(ui)
        }).unwrap_or(false) {
            op = Some(Op::Again);
        }
    });
    dock.fill(|area| area.stick(Stick::Left, [area.width(), size::TOOL]).draw(ui, |cell| {
        let weapons: Vec<(TagId, &str)> = app.tags.tags().iter().filter(|t| &t.group.0 == b"weap").map(|t| (t.id, tag_tree::leaf(&t.name))).collect();
        let names: Vec<&str> = weapons.iter().map(|(_, name)| *name).collect();
        let on = view.holds.and_then(|id| weapons.iter().position(|(w, _)| *w == id));
        let tip = Tip::new("Weapon", "What is in your hands");
        let shown = on.map_or("Your own", |n| names[n]);
        if let Some(n) = Combo::new("tag-try-weapon", tip, shown, cell.width()).bar().off(off).choose(ui, &names, on.unwrap_or(names.len())) {
            op = Some(Op::Hold(weapons[n].0));
        }
    }));
    op
}

/// The offline Damage preview, including its part list, stays put at launch.
fn hurting(cx: &mut Cx<'_, '_>, id: TagId, actions: Area, body: Area) -> String {
    let ui = cx.ui;
    let hurt = cx.app.model_hurt(id);
    let known = hurt.as_ref().err().map(String::as_str);
    let mut blow = None;
    let buttons = actions.columns(&[Len::Is(size::TOOL); 2], bar::NEXT);
    if buttons[0].stick(Stick::Centre, [size::TOOL; 2]).draw(ui, |cell| {
        Tool::new("tag-try-destroy", Icon::Skull, "Destroy it", "Shows it with nothing left").off(known).side(cell.width()).show(ui)
    }).unwrap_or(false) {
        blow = Some(Blow::Left(0.0));
    }
    let mend_off = known.or(hurt.as_ref().is_ok_and(|(_, hurt)| hurt.is_new()).then_some("It is as new"));
    let mend = buttons[1].stick(Stick::Centre, [size::TOOL; 2]).draw(ui, |cell| {
        Tool::new("tag-try-mend", Icon::Undo, "Mend it", "Shows it as new").off(mend_off).side(cell.width()).show(ui)
    }).unwrap_or(false);

    let mut dock = Dock::new(ui, body);
    if let Ok((plan, hurt)) = &hurt
        && !plan.parts.is_empty()
    {
        let rows = (plan.parts.len() as f32 * size::row()).min((body.height() * 0.4).max(size::row()));
        let list = dock.cut(Edge::Bottom, Len::Is(rows));
        dock.fill(|body| model(cx, id, body.size()));
        list.scroll(ui, "##tag-try-parts", |column| {
            column.put(|width| {
                for (n, part) in plan.parts.iter().enumerate() {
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
                }
            });
        });
    } else {
        dock.fill(|body| model(cx, id, body.size()));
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
