//! The Sound document's recording desk. Device access and destructive edits
//! go through the same app commands as the recording API.

mod clean;
mod takes;

use std::collections::BTreeMap;

use dear_imgui_rs::{FocusedFlags, Key, Ui};

use super::{Held, act, pressed};
use crate::app::mixes::{ByHand, MixAction, TakeOptions};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::device::DeviceRow;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{audio, bar, button, words};
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

const RECORD_PANEL: f32 = 174.0;
const TIME_WIDTH: f32 = 128.0;
const STOP_WIDTH: f32 = 176.0;
const STOP_HEIGHT: f32 = 40.0;
const COMPARE_PANEL: f32 = 308.0;

#[derive(Default)]
pub(super) struct Record {
    sounds: BTreeMap<u64, State>,
}

struct State {
    count_in: f32,
    round: bool,
    destination: Option<u64>,
    snap: bool,
    join_ms: f32,
    settings_open: bool,
    room_open: bool,
    listed: bool,
    takes: takes::Takes,
    clean: clean::Clean,
}

impl Default for State {
    fn default() -> Self {
        Self {
            count_in: 3.0,
            round: false,
            destination: None,
            snap: true,
            join_ms: 20.0,
            settings_open: true,
            room_open: true,
            listed: false,
            takes: takes::Takes::default(),
            clean: clean::Clean::default(),
        }
    }
}

impl Record {
    fn state(&mut self, cx: &Cx<'_, '_>, id: u64) -> &mut State {
        self.sounds.retain(|number, _| cx.app.mixes.get(*number).is_ok());
        self.sounds.entry(id).or_default()
    }

    pub(super) fn press(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        self.state(cx, id).press(cx, id);
    }

    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>, id: u64, _held: &mut Held) {
        let state = self.state(cx, id);
        let ui = cx.ui;
        let taking = cx.app.mix_recorder(id).is_some_and(|r| r.is_taking());
        let (_, _, mut along) = cx.app.mix_inputs();
        let selection = state.takes.candidate(cx, id);
        let [best, snap, monitor, blend, use_part, pick, put] = bar::action_group(ui, |row| {
            let tool = |row: &mut bar::ActionGroup<'_>, tool: Tool<'_>| row.item(size::TOOL, |ui| tool.show(ui));
            let best = tool(row, Tool::new("record-show-parts", Icon::Star, "Best parts", "Show the best parts and their sources").switch(state.takes.showing));
            let snap = tool(row, Tool::new("record-snap", Icon::Snap, "Catch the edges", "Keep a drag exactly on the nearby take edges").switch(state.snap));
            let monitor = tool(row, Tool::new("record-monitor", Icon::Headset, "Hear the rest", "Play the other tracks in your headphones for the next take").switch(along));
            let editing_off = taking.then_some("Stop the recording to edit its takes");
            let blend = row.show(Button::new("record-blend", "Blend the joins", "Turn the short fades between chosen parts on or off").off(editing_off));
            let use_part = row.show(Button::new("record-use-part", "Use this part", "Mark the selected stretch, or use the whole chosen take").off(selection.is_none().then_some("Choose a take or a stretch of it")));
            let pick = row.show(Button::new("record-pick-parts", "Pick for me", "Choose a full take with the clearest level above its quiet").icon(Icon::Star).off(editing_off.or(state.takes.track(cx, id).is_none().then_some("Record at least one take"))));
            let put = row.show(Button::new("record-put-parts", "Put it on the track", "Make these take parts play as one undoable edit").tone(Tone::Primary)
                .off(editing_off.or(state.takes.parts.is_empty().then_some("Drag across a take to mark a part"))));
            [best, snap, monitor, blend, use_part, pick, put]
        });
        if best {
            state.takes.showing = !state.takes.showing;
        }
        if snap {
            state.snap = !state.snap;
        }
        if monitor {
            along = !along;
            cx.app.mix_play_along(along);
        }
        if blend {
            state.join_ms = if state.join_ms > 0.0 { 0.0 } else { 20.0 };
        }
        if use_part && let Some(part) = selection {
            state.takes.choose(cx, id, part);
        }
        if pick && let Some(track) = state.takes.track(cx, id) {
            match cx.app.mix_take_pick(id, track) {
                Ok(part) => {
                    state.takes.parts.clear();
                    state.takes.choose(cx, id, part);
                }
                Err(why) => cx.app.error(why),
            }
        }
        if put {
            let settings = state.clean.settings(cx, id, state.takes.track(cx, id), state.takes.parts.first().map(|part| part.from));
            match cx.app.mix_place_comp(id, &state.takes.parts, f64::from(state.join_ms), settings) {
                Ok(_) => state.takes.parts.clear(),
                Err(why) => cx.app.error(why),
            }
        }
    }

    pub(super) fn document(&mut self, cx: &mut Cx<'_, '_>, id: u64, _held: &mut Held) {
        let state = self.state(cx, id);
        let ui = cx.ui;
        let taking = cx.app.mix_recorder(id).is_some_and(|r| r.is_taking());
        if cx.app.mix_recorder(id).is_some() && ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS)
            && !ui.io().want_text_input() && !ui.is_any_item_active()
        {
            if pressed(ui, Key::Escape) {
                crate::ui::interact::consume_escape();
                if taking {
                    if let Err(why) = cx.app.mix_take_cancel(id) {
                        cx.app.error(why);
                    }
                } else {
                    cx.app.mix_deafen();
                }
            } else if pressed(ui, Key::Space) {
                state.press(cx, id);
            }
        }
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        if cx.app.mix_recorder(id).is_some() || !state.takes.has_takes(cx, id) {
            dock.top(RECORD_PANEL, |area| state.capture(cx, id, area.width()));
        } else if !taking {
            dock.top(size::TOOL, |area| {
                area.pad(Pad::all(space::ICON)).draw(ui, |cell| state.record_button(cx, id, cell.width().min(STOP_WIDTH), false));
            });
        }
        if !taking && state.clean.shows(cx, id) && cx.room[1] > 460.0 {
            dock.bottom(COMPARE_PANEL, |area| state.clean.comparison(cx, id, area.size()));
        }
        let snap = state.snap;
        let settings = state.clean.settings(cx, id, state.takes.track(cx, id), state.takes.parts.first().map(|part| part.from));
        dock.fill(|area| state.takes.draw(cx, id, area.size(), snap, state.join_ms, settings));
    }

    pub(super) fn microphones(&mut self, cx: &mut Cx<'_, '_>, id: u64, _held: &mut Held) {
        let state = self.state(cx, id);
        if !state.listed {
            cx.app.mix_list_inputs();
            state.listed = true;
        }
        let ui = cx.ui;
        let mic = cx.app.mix_recorder(id);
        let taking = mic.is_some_and(|r| r.is_taking());
        let peak = mic.map(|r| r.level());
        let (names, current, mut along) = cx.app.mix_inputs();
        let names = names.iter().map(|input| input.name.clone()).collect::<Vec<_>>();
        let mut pick = None;
        let mut gain = cx.app.mix_input_gain_db() as f32;
        let mut gain_changed = false;
        let mut along_changed = false;
        let mut stop = false;
        let mut refresh = false;
        Area::here(ui, cx.room).scroll(ui, "##record-microphones", |column| {
            column.put(|width| {
                bar::pane_header(ui, width, || {
                    refresh = Tool::new("record-list-inputs", Icon::Refresh, "What is on this Mac", "Refresh the list of microphones without opening them").show(ui);
                    bar::next(ui);
                    bar::said(ui, "What is on this Mac");
                });
            });
            column.put(|width| {
                let fonts = cx.studio.fonts();
                for (n, name) in std::iter::once("System microphone").chain(names.iter().map(String::as_str)).enumerate() {
                    let chosen = current.map_or(0, |index| index + 1) == n;
                    let tip = Tip::new(name, "A press selects and opens this microphone").key(Bound::Focused("Return"));
                    let reason = cx.app.mix_capture_refusal().or(taking.then_some("Stop the take before changing microphones"))
                        .or_else(|| ByHand::of(cx.studio).is_none().then_some("A person can open this microphone in the window"));
                    let _off = crate::ui::kit::touch::disabled::off(ui, reason);
                    if (DeviceRow {
                        id: &format!("record-input-{n}"), tip, picture: None,
                        status: if chosen && mic.is_some() { "Microphone on" } else { "Microphone off" },
                        selected: chosen, away: false,
                        progress: peak.filter(|_| chosen).and_then(|v| db(v)).map(|d| ((d + 60.0) / 60.0).clamp(0.0, 1.0)),
                    }).show_in(ui, &fonts, true, crate::ui::kit::device::DeviceRowDetails {
                        width, model: None, status_ink: None,
                    }).clicked && reason.is_none() {
                        pick = Some(n.checked_sub(1));
                    }
                }
            });
            column.put(|_| form::section(ui, "record-settings", "While you record", "", &mut state.settings_open, || {
                land::number(ui, "record-count-in", Tip::new("Count in", "Give yourself this long before the take keeps sound"),
                    3.0, &mut state.count_in, |field| field.ends([0.0, 10.0]).step(0.1, 0).unit("s"));
                along_changed = button::check(ui, "record-along", &Tip::new("Hear the rest", "Play the other tracks in your headphones for the next take"), &mut along, false, None);
                gain_changed = land::number(ui, "record-gain", Tip::new("How loud", "Set input gain before the recording and its meter"),
                    0.0, &mut gain, |field| field.ends([-60.0, 24.0]).step(0.25, 1).unit("dB"));
                if let Ok(mix) = cx.app.mixes.get(id) {
                    let tracks = &mix.project().tracks;
                    let names = std::iter::once("Picked track").chain(tracks.iter().map(|track| track.name.as_str())).collect::<Vec<_>>();
                    let selected = state.destination.and_then(|id| tracks.iter().position(|track| track.id == id)).map_or(0, |index| index + 1);
                    if let Some(at) = land::choice(ui, "record-destination", Tip::new("Goes on to", "The track the next take will go on"), &names, selected) {
                        state.destination = at.checked_sub(1).map(|index| tracks[index].id);
                    }
                    let may_round = mix.stretch.is_some() || mix.project().loop_points.is_some();
                    button::check(ui, "record-round", &Tip::new("Round again", "Make a separate take each time the picked stretch repeats"), &mut state.round,
                        false, (!may_round).then_some("Pick a stretch or set the loop marks first"));
                }
            }));
            column.put(|_| form::section(ui, "record-room", "This room", "", &mut state.room_open, || {
                let profile = state.clean.profile();
                fact(ui, "record-room-floor", "With nobody talking", &profile.and_then(|p| p.floor_db).map_or_else(|| "Not measured".into(), |db| format!("{db:.0} dB")));
                fact(ui, "record-room-hum", "Hum", &profile.and_then(|p| p.hum_hz).map_or_else(|| "Not measured".into(), |hz| format!("{hz} Hz")));
                fact(ui, "record-room-echo", "Echo", "Not measured");
            }));
            if mic.is_some() {
                stop = column.put(|width| Button::new("record-mic-off", "Turn it off", "Turn the microphone off. A take already in progress is kept")
                    .off(taking.then_some("Stop or drop the take first")).width(width).show(ui));
            }
        });
        if refresh {
            cx.app.mix_list_inputs();
        }
        if let Some(input) = pick && let Some(by) = ByHand::of(cx.studio)
            && let Err(why) = cx.app.mix_pick_input(id, input, by)
        {
            cx.app.error(why);
        }
        if stop {
            cx.app.mix_deafen();
        }
        if along_changed {
            cx.app.mix_play_along(along);
        }
        if gain_changed && let Err(why) = cx.app.mix_set_input_gain_db(f64::from(gain)) {
            cx.app.error(why);
        }
    }

    pub(super) fn properties(&mut self, cx: &mut Cx<'_, '_>, id: u64, held: &mut Held) {
        let state = self.state(cx, id);
        let selected = state.takes.candidate(cx, id).map(|part| part.clip);
        let first = state.takes.parts.first().map(|part| part.from);
        state.clean.properties(cx, id, held, selected, &mut state.join_ms, first);
    }
}

impl State {
    fn record_button(&mut self, cx: &mut Cx<'_, '_>, id: u64, width: f32, large: bool) {
        let ui = cx.ui;
        let mic = cx.app.mix_recorder(id);
        let taking = mic.is_some_and(|r| r.is_taking());
        let round = cx.app.mixes.get(id).ok().and_then(|mix| mix.stretch.as_ref().map(|s| (s.from, s.to))
            .or(mix.project().loop_points.map(|range| (range.from, range.to))));
        let off = match (taking, mic.is_some()) {
            (true, _) => None,
            (false, true) => (self.round && round.is_none()).then_some("Pick a stretch or set the loop marks first"),
            _ => cx.app.mix_capture_refusal().or(ByHand::of(cx.studio).is_none().then_some("A person can turn the microphone on in the window")),
        };
        let (name, description, tone, icon) = match (taking, mic.is_some()) {
            (true, _) => ("Stop", "Keep this take. Escape drops it", Tone::Danger, Icon::Stop),
            (false, true) => ("Record", "Begin the take on the chosen track", Tone::Primary, Icon::Record),
            _ => ("Record", "Turn on the microphone so you can set its level and begin a take", Tone::Primary, Icon::Record),
        };
        let button = Button::new("record-take", name, description).tone(tone).icon(icon).width(width).off(off);
        let button = if large { button.big() } else { button };
        if button.show(ui) {
            self.press(cx, id);
        }
    }

    fn press(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        if let Some(why) = cx.app.mix_capture_refusal() {
            cx.app.info(why);
            return;
        }
        let mic = cx.app.mix_recorder(id);
        let taking = mic.is_some_and(|r| r.is_taking());
        if taking {
            cx.actions.push(act(MixAction::TakeEnd));
        } else if mic.is_some() {
            let round = cx.app.mixes.get(id).ok().and_then(|mix| mix.stretch.as_ref().map(|s| (s.from, s.to))
                .or(mix.project().loop_points.map(|range| (range.from, range.to))));
            let (at, to) = if self.round { round.map_or((None, None), |(a, b)| (Some(a), Some(b))) } else { (None, None) };
            let options = TakeOptions { count_in: f64::from(self.count_in), to, along: None, round: self.round };
            if let Err(why) = cx.app.mix_take_begin_with(id, at, self.destination, options) {
                cx.app.error(why);
            }
        } else if let Some(by) = ByHand::of(cx.studio) && let Err(why) = cx.app.mix_listen(id, by) {
            cx.app.error(why);
        }
    }

    fn capture(&mut self, cx: &mut Cx<'_, '_>, id: u64, width: f32) {
        let ui = cx.ui;
        let meter = cx.app.mix_recorder(id).map(|r| (r.seconds(), r.count_in(), db(r.level()), db(r.loudest()), r.is_deaf()));
        let cols = [Len::Is(STOP_WIDTH + 2.0 * space::EDGE), Len::Is(TIME_WIDTH), Len::REST];
        layout::across(ui, [width, RECORD_PANEL], &cols, space::EDGE, |n, cell| {
            let cell = cell.pad(Pad::all(space::EDGE));
            match n {
                0 => {
                    let area = cell.stick(Stick::Centre, [cell.width(), STOP_HEIGHT + size::ROW]);
                    area.draw(ui, |cell| {
                        self.record_button(cx, id, cell.width(), true);
                        if meter.is_some() {
                            words::muted(ui, "Space to keep it. Esc to drop it.");
                        }
                    });
                }
                1 => cell.draw(ui, |_| {
                    if let Some((seconds, count, ..)) = meter {
                        if count > 0.0 {
                            words::readout(ui, &format!("{:.0}", count.ceil()), None);
                            words::muted(ui, "Count in");
                        } else {
                            words::readout(ui, &format!("{seconds:.1} s"), None);
                        }
                    }
                }).unwrap_or_default(),
                _ => cell.draw(ui, |cell| {
                    let (now, peak) = meter.map_or((None, None), |(_, _, now, peak, _)| (now, peak));
                    audio::meter(ui, "record-level", [cell.width(), 84.0], now, peak);
                    if let Some((_, _, now, peak, deaf)) = meter {
                        let warning = if deaf { "The microphone hears nothing" } else if now.is_some_and(|v| v >= -3.0) { "Too loud" } else { "How loud" };
                        let speech = format!("{warning}. {} now, {} at its loudest.", db_words(now), db_words(peak));
                        feedback::message(ui, if deaf { Level::Warning } else { Level::Info }, &speech, cell.width());
                    }
                }).unwrap_or_default(),
            }
        });
    }
}

fn db(value: f32) -> Option<f32> {
    (value > 0.0).then(|| 20.0 * value.log10())
}

fn db_words(value: Option<f32>) -> String {
    value.map_or_else(|| "silence".into(), |db| format!("{db:.1} dB"))
}

fn fact(ui: &Ui, id: &str, name: &str, value: &str) {
    let tip = Tip::new(name, "Read from the recorded samples");
    land::property(ui, id, tip, None, |width| {
        crate::ui::kit::field::Shown::new(id, tip, value, width).show(ui);
    });
}
