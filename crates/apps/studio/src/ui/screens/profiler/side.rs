//! The panes round the frames: the recordings kept, what ran in the picked
//! frame, the hitches seen, and what runs beside the game.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use dear_imgui_rs::{Key, Ui};
use perf_recording::{Frame, Hitch, Part};

use super::{Does, bytes, count, ms, open, part, run};
use crate::app::App;
use crate::app::films::date_line;
use crate::app::profiler::{Against, Entry, Jump, Line, Shown, object_argument};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::TextField;
use crate::ui::kit::rename::Draft;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, feedback, form, pane, row, touch};
use crate::ui::shell::Cx;

/// The parts a frame lists of each kind.
const LISTED: usize = 8;

pub(super) struct Side {
    /// The recording being renamed and its new name; whether the field has
    /// had the keyboard yet.
    rename: Option<Draft<String>>,
    /// The hitch picked, by when it was seen and its frame's number.
    hitch: Option<(u64, u64)>,
    open: [bool; 4],
    folded: BTreeSet<String>,
    summary: bool,
    live: bool,
    beside: bool,
    beside_height: Option<f32>,
    targets: bool,
    show_hitches: bool,
    selected_process: Option<&'static str>,
}

impl Default for Side {
    fn default() -> Self {
        Self {
            rename: None, hitch: None, open: [true; 4],
            live: true, beside: true, beside_height: None, targets: true,
            folded: BTreeSet::new(), summary: true, show_hitches: true, selected_process: None,
        }
    }
}

/// A name and what it is, on a line.
fn fact(ui: &Ui, id: &str, name: &str, value: &str, does: &str) {
    row::Row::new(&format!("profiler-fact-{id}"), name).list().note(value).does(does).show(ui);
}

pub(super) fn legible(name: &str) -> String {
    let mut label = match name {
        "ai" => return "AI".into(),
        "havok_agent_collide" => return "Check contacts".into(),
        _ => name.rsplit(['/', '\\']).next().unwrap_or(name).replace(['_', '-'], " "),
    };
    if let Some(first) = label.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    label
}

/// `parts`, each with how long it took, and the objects its longest call
/// was given to go to.
fn parts(ui: &Ui, app: &mut App, group: &str, parts: &[Part]) {
    for p in parts.iter().take(LISTED) {
        let id = format!("profiler-part-{group}-{}", p.name);
        let calls = if p.calls > 1 { format!("{} calls, ", p.calls) } else { String::new() };
        let note = format!("{calls}{} ms", ms(p.ms));
        let object = p.given.iter().find(|(k, word)| object_argument(k, word)).map(|(_, word)| word.clone());
        let longest = p.max_ms.map(|m| format!("Its longest call took {} ms", ms(m))).unwrap_or_default();
        let given: Vec<String> = p.given.iter().map(|(k, w)| format!("{k} {w}")).collect();
        let does = match (longest.is_empty(), given.is_empty()) {
            (false, false) => format!("{longest}, given {}", given.join(", ")),
            (false, true) => longest,
            _ => "It ran in this frame".to_owned(),
        };
        let name = legible(&p.name);
        let does = format!("{does}. {}", p.name);
        let row = row::Row::new(&id, &name).list().note(&note).does(&does);
        let hit = match &object {
            Some(_) => row.trail(Icon::Target, "Go to it", "Shows the object its longest call was given in the World").show(ui),
            None => row.show(ui),
        };
        let mut to = None;
        if hit.trail || hit.opened {
            to = object.clone().map(|object| Jump { object, tag: false });
        }
        if let Some(object) = object
            && let Some(_menu) = menu::context(ui, &id, &hit.at)
        {
            for (tag, words, does, icon) in [(false, "Go to it", "Shows it in the World", Icon::Target), (true, "Open its tag", "Opens the tag it was made from", Icon::Crate)] {
                if MenuRow::new(words, words).does(does).icon(icon).show(ui) {
                    to = Some(Jump { object: object.clone(), tag });
                }
            }
        }
        if to.is_some() {
            app.profiler.jump = to;
        }
    }
}

/// Permanent records and the short live strip have independent hitch lists.
fn strip_hitches(ui: &Ui, app: &mut App, open: &mut bool, focused: bool) {
    let told = app.profiler.told();
    if told.hitches.is_empty() {
        return;
    }
    let label = if app.profiler.shown == Shown::Live { "in this strip" } else { "in this recording" };
    let note = format!("{} {label}", told.hitches.len());
    part(ui, "frame-hitches", "Hitches", &note, open, || {
        let columns = [
            row::Column { title: "Frame", width: 84.0, right: false },
            row::Column { title: "Time", width: 88.0, right: false },
            row::Column { title: "Tick", width: 0.0, right: false },
        ];
        let _ = row::table_head(ui, "profiler-hitches-head", &columns, None);
        for h in &told.hitches {
            let frame = &h.frame;
            let name = frame.number.to_string();
            let id = format!("frame-hitch-{}", frame.number);
            let tick = frame.sim.as_ref().map(|s| format!("{} ms", ms(s.ms))).unwrap_or_default();
            let time = format!("{} ms", ms(frame.ms));
            let cells = [name.as_str(), &time, &tick];
            let does = format!("Shows this frame in the strip. A usual frame took {} ms", ms(h.usual_ms));
            let picked = app.profiler.picked == Some(frame.number);
            let tip = Tip::new(&name, &does);
            let hit = row::drawn_row(ui, &id, &tip, &columns, picked, focused, |n, at, width, colour| {
                row::cell(ui, &columns[n], at, width, size::row(), colour, cells[n]);
            });
            if hit.clicked {
                app.profiler.pick(Some(frame.number));
            }
        }
    });
}

fn call_actions(ui: &Ui, app: &mut App, calls: &[Part]) {
    let Some((call, object)) = calls.iter().find_map(|p| {
        let (_, word) = p.given.iter().find(|(key, value)| object_argument(key, value))?;
        Some((p, word))
    }) else { return };
    let off = (!app.profiler.paired()).then_some("Connect the game that recorded this object first");
    let name = legible(&call.name);
    bar::action_group(ui, |row| {
        let object_tip = format!("Shows the object passed to {name} in the World");
        let tag_tip = format!("Opens the tag of the object passed to {name}");
        let go = Button::new("frame-go", "Go to object", &object_tip).key(Bound::Own("J")).icon(Icon::Target);
        let tag = Button::new("frame-tag", "Open tag", &tag_tip).icon(Icon::Crate);
        if row.show(go.off(off)) {
            app.profiler.jump = Some(Jump { object: object.clone(), tag: false });
        }
        if row.show(tag.off(off)) {
            app.profiler.jump = Some(Jump { object: object.clone(), tag: true });
        }
    });
}

impl Side {
    pub(super) fn draw(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "recordings" => self.left(cx),
            "hitches" => self.hitches(cx),
            _ => {
                let p = &cx.app.profiler;
                match p.picked.and_then(|n| p.showing()?.frame(n)).cloned() {
                    Some(f) => {
                        let room = cx.room;
                        self.frame(cx, &f, room, true);
                    }
                    None if !cx.app.profiler.told().hitches.is_empty() => {
                        touch::scroll(cx.ui, "##profiler-frame", cx.room, || {
                            strip_hitches(cx.ui, cx.app, &mut self.show_hitches, cx.focused);
                        });
                    }
                    None if cx.app.profiler.showing().is_none_or(|r| r.frames.is_empty()) => {
                        let ui = cx.ui;
                        touch::scroll(ui, "##profiler-targets", cx.room, || {
                            part(ui, "frame-targets", "Frame time limits", "", &mut self.targets, || {
                                for line in Line::ALL {
                                    let name = format!("{} fps", line.fps());
                                    let note = format!("{} ms", ms(line.ms()));
                                    let id = format!("frame-target-{}", line.fps());
                                    let row = row::Row::new(&id, &name)
                                        .list().note(&note).selected(line == cx.app.profiler.line, cx.focused);
                                    if row.does("Set the line on the chart. Slower frames appear in gold.").show(ui).clicked {
                                        cx.app.profiler.line = line;
                                    }
                                }
                            });
                        });
                    }
                    None => {
                        feedback::empty(cx.ui, "profiler-no-frame", Icon::Clock, "Choose a frame", "Select a bar to see its calls and timings.", None, cx.room);
                    }
                }
            }
        }
    }

    // ---- recordings ------------------------------------------------------

    fn left(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, [w, h]) = (cx.ui, cx.room);
        let [x, y] = ui.cursor_screen_pos();
        let top = size::PANE_TOOLS + size::BAND + size::row();
        if cx.app.profiler.beside.is_empty() || h < top + size::PANE_GAP + size::BAND {
            return self.recordings(cx, h);
        }
        let limit = h - top - size::PANE_GAP;
        let usual = (h - 488.0 - size::PANE_GAP).max(size::BAND + size::row()).min(limit);
        let mut height = self.beside_height.unwrap_or(usual).min(limit);
        let below = if self.beside { height } else { size::BAND };
        let above = h - below - size::PANE_GAP;
        self.recordings(cx, above);
        ui.set_cursor_screen_pos([x, y + above]);
        if self.beside {
            let split = pane::Splitter {
                id: "profiler-process-size", upright: false, length: w, after: true,
                usual: &[usual], ends: [(size::BAND + size::row()).min(limit), limit],
            };
            if split.show(ui, &mut height) {
                self.beside_height = Some(height);
            }
        }
        ui.set_cursor_screen_pos([x, y + h - below]);
        form::band(ui, "profiler-beside", "Beside Studio", "", &mut self.beside);
        if self.beside && below > size::BAND {
            self.beside(cx, [w, below - size::BAND]);
        }
    }

    fn recordings(&mut self, cx: &mut Cx<'_, '_>, h: f32) {
        let (ui, w) = (cx.ui, cx.room[0]);
        let shown = match &cx.app.profiler.shown {
            Shown::Kept(id) => Some(id.clone()),
            Shown::Live => None,
        };
        let external = shown.as_deref().and_then(|id| cx.app.profiler.files.entry(id)).is_some_and(Entry::elsewhere);
        let (remove, reason) = if external {
            ("Remove from list", "Leaves the original file in its folder")
        } else {
            ("Delete", "Deletes the recording shown")
        };
        let none = shown.is_none().then_some("Pick a recording first").or_else(|| shown.as_deref().and_then(|id| cx.app.profiler.remove_off(id)));
        let io = ui.io();
        let mut undo = cx.focused && super::free(ui) && !io.key_super() && !io.key_ctrl() && !io.key_alt() && ui.is_key_pressed_with_repeat(Key::Y, false);
        let mut delete = None;
        bar::pane_tools(ui, w, size::TOOL, |end| match end {
            bar::End::Left => {
                if Tool::new("recordings-open", Icon::Open, "Open a recording", "A recording, a bench's table of frames, or a trace").key(Bound::Own("O")).show(ui) {
                    run(cx.app, Does::Open);
                }
                bar::next(ui);
                if Tool::new("recordings-bench", Icon::FolderOpen, "Open a bench", "The folder a lab bench left").show(ui) {
                    open(&mut cx.app.profiler, true);
                }
                bar::next(ui);
                let no_undo = (!cx.app.profiler.can_undo_recording()).then_some("No recording edit to undo");
                undo |= Tool::new("recordings-undo", Icon::Undo, "Undo", "Restores the last name, removal, reference or cleared history")
                    .off(no_undo).key(Bound::Own("Y")).show(ui);
            }
            bar::End::Right => {
                if Tool::new("recordings-delete", Icon::Delete, remove, reason).key(Bound::Own("Delete")).off(none).show(ui) {
                    delete.clone_from(&shown);
                }
            }
        });
        if undo && let Err(why) = cx.app.profiler.undo_recording() {
            cx.app.info(why);
        }
        let list: Vec<Entry> = cx.app.profiler.files.list().to_vec();
        touch::scroll(ui, "##profiler-recordings", [w, (h - size::PANE_TOOLS).max(1.0)], || {
            part(ui, "recording-source", "Live", "", &mut self.live, || {
                let p = &mut cx.app.profiler;
                let label = if p.paired() { "The running game" } else if p.live().frames.is_empty() { "Game" } else { "Last game" };
                let note = match (p.held(), p.live().spread()) {
                    (true, _) => "Held".to_owned(),
                    (false, Some(spread)) => format!("{:.0} fps", spread.fps()),
                    _ => String::new(),
                };
                let row = row::Row::new("recording-live", label).list().icon(Icon::Link).selected(shown.is_none(), cx.focused);
                if row.note(&note).does("Show the last 30 seconds of gameplay").show(ui).clicked {
                    p.show(Shown::Live);
                }
            });
            let mut groups = BTreeMap::<Option<&str>, Vec<&Entry>>::new();
            for entry in &list {
                groups.entry(entry.head.map.as_deref()).or_default().push(entry);
            }
            for (map, entries) in groups {
                let name = map.map(|m| cx.app.name_of_map(m)).unwrap_or_else(|| "No level".into());
                let key = format!("recording-group-{}", map.unwrap_or(""));
                let mut open = !self.folded.contains(&key);
                part(ui, &key, &name, &entries.len().to_string(), &mut open, || {
                    for e in entries {
                        self.recording(cx, e, shown.as_deref() == Some(e.id.as_str()), &mut delete);
                    }
                });
                if open {
                    self.folded.remove(&key);
                } else {
                    self.folded.insert(key);
                }
            }
            if let Some(e) = list.iter().find(|e| matches!(&cx.app.profiler.shown, Shown::Kept(id) if *id == e.id)) {
                let level = e.head.map.as_deref().map(|map| cx.app.name_of_map(map));
                let p = &mut cx.app.profiler;
                let told = p.told();
                let for_level = p.against_id().and_then(|id| p.files.entry(&id)).map(|against| against.head.name.clone());
                let good = p.files.is_good(&e.id);
                let can_mark_good = p.showing().and_then(|r| r.map()).is_some();
                part(ui, "recording-summary", &e.head.name, if e.elsewhere() { "Opened" } else { "Kept" }, &mut self.summary, || {
                    if let Some(level) = level {
                        fact(ui, "recording-level", "Level", &level, "The level this recording was taken on");
                    }
                    if let Some(spread) = e.head.spread {
                        fact(ui, "length", "Length", &format!("{:.2} s", e.head.length_ms / 1000.0), "Sum of the recorded frame times");
                        fact(ui, "frames", "Frames", &count(spread.frames as u64), "Game frames in the recording");
                    }
                    if p.showing().is_some() {
                        fact(ui, "hitches", "Hitches", &count(told.hitches.len() as u64), "Slow frames in this recording. Pick one in Frame");
                    }
                    if let Some(reference) = for_level {
                        fact(ui, "recording-against", "Against", &reference, "The recording the costs are compared with");
                    }
                });
                if self.summary && !good && can_mark_good {
                    let mut mark = false;
                    bar::pane_tools(ui, ui.content_region_avail()[0], 0.0, |end| {
                        if matches!(end, bar::End::Left) {
                            let make_good = Button::new("recording-make-good", "Make last good", "Use this recording as the reference for this level")
                                .icon(Icon::Star).key(Bound::Own("G"));
                            mark = bar::centred(ui, size::button(), || make_good.show(ui));
                        }
                    });
                    if mark {
                        run(cx.app, Does::Good);
                    }
                }
            }
        });
        if let Some(id) = delete
            && let Err(why) = cx.app.profiler.remove_recording(&id)
        {
            cx.app.info(why);
        }
    }

    fn recording(&mut self, cx: &mut Cx<'_, '_>, e: &Entry, on: bool, delete: &mut Option<String>) {
        let ui = cx.ui;
        if self.named(cx, e) {
            return;
        }
        let app = &mut *cx.app;
        let good = e.head.map.as_deref().and_then(|map| app.profiler.files.good(map)) == Some(e.id.as_str());
        let against = app.profiler.against == Against::Kept(e.id.clone());
        let fps = e.head.spread.map_or_else(String::new, |s| format!("{:.0} fps", s.fps()));
        let map = e.head.map.as_deref().map(|m| app.name_of_map(m)).unwrap_or_else(|| "No level".into());
        let build = e.head.build.as_deref().map(|b| format!(", build {b}")).unwrap_or_default();
        let when = if e.head.ended > 0 { format!(", {}", date_line(e.head.ended)) } else { String::new() };
        let good_words = if good { ". The last good one of its level" } else { "" };
        let does = format!("{map}, {:.1} s from {}{when}{build}{good_words}", e.head.length_ms / 1000.0, e.head.source.words());
        let icon = if good { Icon::Star } else { Icon::Record };
        let id = format!("recording-{}", e.id);
        let hit = row::Row::new(&id, &e.head.name).list().icon(icon).selected(on, cx.focused).note(&fps).does(&does).show(ui);
        if hit.clicked {
            app.profiler.show(Shown::Kept(e.id.clone()));
        }
        if hit.at.key(ui, Key::Delete) || hit.at.key(ui, Key::Backspace) {
            *delete = Some(e.id.clone());
        }
        let away = e.elsewhere().then_some("It is a file of another folder");
        let mut rename = hit.rename && away.is_none();
        if let Some(_menu) = menu::context(ui, &id, &hit.at) {
            if MenuRow::new("recording-against", "Compare with this recording").does("Every cost is put beside this one's").icon(Icon::Measure).mark(against).show(ui) {
                app.profiler.hold_against(if against { Against::Good } else { Against::Kept(e.id.clone()) });
            }
            menu::rule(ui);
            if MenuRow::new("recording-rename", "Rename").does("Gives it another name").key(Bound::Own("F2")).off(away).show(ui) {
                rename = true;
            }
            let (action, does) = if e.elsewhere() { ("Remove from list", "Leaves the original file in its folder") } else { ("Delete", "Deletes it from this Mac") };
            if MenuRow::new("recording-delete", action).does(does).icon(Icon::Delete).key(Bound::Own("Delete")).off(app.profiler.remove_off(&e.id)).danger().show(ui) {
                *delete = Some(e.id.clone());
            }
        }
        if rename {
            self.rename = Some(Draft::new(e.id.clone(), &e.head.name));
        }
    }

    /// The field its new name is typed in, in its row's place.
    fn named(&mut self, cx: &mut Cx<'_, '_>, e: &Entry) -> bool {
        let ui = cx.ui;
        let Some(draft) = self.rename.as_mut().filter(|draft| draft.of == e.id) else { return false };
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0];
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        let field = TextField::new("recording-name", Tip::new("Name", "Return keeps it").key(Bound::Own("Return")), "Name", w - 2.0 * space::EDGE);
        let finished = draft.show_checked(ui, field, |name| cx.app.profiler.rename_recording(&e.id, name));
        touch::end_at(ui, [x, y + size::ROW]);
        if finished.is_some() {
            self.rename = None;
        }
        true
    }

    // ---- a frame ---------------------------------------------------------

    fn frame(&mut self, cx: &mut Cx<'_, '_>, f: &Frame, room: [f32; 2], strip: bool) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let [time, tick, calls, counts] = &mut self.open;
        touch::scroll(ui, "##profiler-frame", room, || {
            part(ui, "frame-time", &format!("Frame {}", f.number), &format!("{} ms", ms(f.ms)), time, || {
                if let Some(map) = &f.map {
                    fact(ui, "map", "Level", &app.name_of_map(map), "The level it was drawn in");
                }
                if let Some(busy) = f.busy_ms {
                    fact(ui, "busy", "Worked", &format!("{} ms", ms(busy)), "The frame less the time it was held back to keep its rate");
                }
                let phases = ["cpu", "render", "render-wait"];
                let ordered = phases.into_iter().filter_map(|phase| f.phases.get(phase).map(|duration| (phase, duration)));
                let other = f.phases.iter().filter(|(phase, _)| !phases.contains(&phase.as_str())).map(|(phase, duration)| (phase.as_str(), duration));
                for (phase, duration) in ordered.chain(other) {
                    let (_, name, does, _) = perf_recording::costs::part(phase);
                    fact(ui, &format!("phase-{phase}"), &legible(name), &format!("{} ms", ms(*duration)), does);
                }
                if let Some(number) = f.tick {
                    fact(ui, "tick", "Tick", &count(number), "The game's tick counter");
                }
                for cause in &f.causes {
                    fact(ui, &format!("cause-{cause}"), &legible(cause), "Reported", "What the game marked as a cause of this long frame");
                }
            });
            if let Some(sim) = &f.sim {
                let words = if sim.ticks == 1 { "1 game tick".to_owned() } else { format!("{} game ticks", sim.ticks) };
                part(ui, "frame-tick", &words, &format!("{} ms", ms(sim.ms)), tick, || {
                    parts(ui, app, "system", &sim.systems);
                    parts(ui, app, "wait", &sim.waits);
                    for (id, name, n, does) in [
                        ("faults", "Page faults", sim.faults, "Memory it touched for the first time"),
                        ("reads", "Page faults from the disk", sim.major_faults, "Memory it waited for the disk to bring"),
                        ("preempted", "Put aside", sim.preempted, "Times the system ran something else instead"),
                    ] {
                        if n > 0 {
                            fact(ui, id, name, &count(n), does);
                        }
                    }
                });
                if !sim.calls.is_empty() || !sim.copies.is_empty() {
                    part(ui, "frame-calls", "Calls", "Longest first", calls, || {
                        parts(ui, app, "call", &sim.calls);
                        parts(ui, app, "copy", &sim.copies);
                        if strip {
                            call_actions(ui, app, &sim.calls);
                        }
                    });
                }
            }
            if !f.counts.is_empty() {
                part(ui, "frame-counts", "Counts", "", counts, || {
                    for (name, n) in &f.counts {
                        fact(ui, name, &legible(name), &count(*n), "The game's own count for this frame");
                    }
                });
            }
            if strip {
                strip_hitches(ui, app, &mut self.show_hitches, cx.focused);
            }
        });
    }

    // ---- hitches ---------------------------------------------------------

    fn hitches(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, [w, h]) = (cx.ui, cx.room);
        let all: Vec<_> = cx.app.profiler.live_hitches().rev().cloned().collect();
        if all.is_empty() {
            let hint = "One is a frame twice as long as those before it, and 8 ms longer";
            feedback::empty(ui, "profiler-no-hitches", Icon::Done, "No hitch", hint, None, [w, h]);
            return;
        }
        bar::pane_tools(ui, w, size::TOOL, |end| match end {
            bar::End::Left => bar::said(ui, "Live history"),
            bar::End::Right => {
                if Tool::new("hitch-clear", Icon::Delete, "Clear history", "Clears the live list. Kept recordings stay intact").show(ui) {
                    cx.app.profiler.clear_hitches();
                    self.hitch = None;
                }
            }
        });
        let key = |h: &Hitch| (h.at, h.frame.number);
        let picked = all.iter().find(|h| self.hitch == Some(key(h))).cloned();
        let left = (h - size::PANE_TOOLS).max(1.0);
        let list = if picked.is_some() { (left * 0.45).round() } else { left };
        touch::scroll(ui, "##profiler-hitches", [w, list], || {
            for hitch in &all {
                let id = format!("hitch-{}-{}", hitch.at, hitch.frame.number);
                let words = format!("{} ms", ms(hitch.frame.ms));
                let top = hitch.frame.sim.as_ref().and_then(|s| s.systems.first()).map(|p| format!("{} took {} ms. ", p.name, ms(p.ms))).unwrap_or_default();
                let map = hitch.frame.map.as_deref().unwrap_or("no level");
                let does = format!("{top}Frame {} in {map}, where a frame usually took {} ms", hitch.frame.number, ms(hitch.usual_ms));
                let note = if hitch.at > 0 { date_line(hitch.at) } else { map.to_owned() };
                let row = row::Row::new(&id, &words).list().icon(Icon::Warning).note(&note).does(&does);
                if row.selected(self.hitch == Some(key(hitch)), cx.focused).show(ui).clicked {
                    self.hitch = Some(key(hitch));
                    let p = &mut cx.app.profiler;
                    // It is kept when its frame is no longer in the strip.
                    if p.shown == Shown::Live && p.live().frame(hitch.frame.number).is_some_and(|f| *f == hitch.frame) {
                        p.pick(Some(hitch.frame.number));
                    }
                }
            }
        });
        if let Some(hitch) = picked {
            self.frame(cx, &hitch.frame, [w, left - list], false);
        }
    }

    // ---- beside ----------------------------------------------------------

    fn beside(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        let ui = cx.ui;
        let processes = &cx.app.profiler.beside;
        if !processes.iter().any(|p| Some(p.name) == self.selected_process) {
            self.selected_process = processes.first().map(|p| p.name);
        }
        touch::scroll(ui, "##profiler-beside", room, || {
            let label = if cx.app.profiler.wants(Instant::now()) { "Live" } else { "Last reading" };
            if let Some(table) = row::Table::data(ui, "##profiler-processes", 3, [0.0; 2]) {
                table.column(label, Some(dear_imgui_rs::TableColumnWidth::Stretch(1.0)));
                table.column("Core", Some(dear_imgui_rs::TableColumnWidth::Fixed(size::VALUE_ROW_INLINE)));
                table.column("Memory", Some(dear_imgui_rs::TableColumnWidth::Fixed(76.0)));
                table.head(&[1, 2]);
                for p in processes {
                    table.row(size::row());
                    table.next_cell();
                    let name = if p.name == "Level renderer" { "Level" } else { p.name };
                    let id = touch::label(name, &format!("beside-process-{}", p.name));
                    let tip = Tip::new(p.name, p.does).note("Core shows the percentage of one processor core in use.");
                    if table.pick(&id, &tip, self.selected_process == Some(p.name), size::row()) {
                        self.selected_process = Some(p.name);
                    }
                    table.next_cell();
                    if let Some(cpu) = p.cpu {
                        row::cell_right(ui, &format!("{cpu:.0}%"));
                    }
                    table.next_cell();
                    if let Some(ram) = p.bytes {
                        row::cell_right(ui, &bytes(ram));
                    }
                }
            }
            if let Some(p) = processes.iter().find(|p| Some(p.name) == self.selected_process) {
                row::group(ui, p.name);
                if let Some(fps) = p.fps {
                    fact(ui, "beside-fps", "Rate", &format!("{fps:.0} fps"), "Frames drawn per second");
                }
                if p.name == "Game" && let Some(map) = cx.app.profiler.live().map() {
                    fact(ui, "beside-level", "Level", &cx.app.name_of_map(map), "The level measured by the live strip");
                }
                if let Some(ram) = p.bytes {
                    fact(ui, "beside-memory", "Memory", &bytes(ram), p.does);
                }
                if let Some(frame) = p.frame_ms {
                    fact(ui, "beside-frame", "Frame time", &format!("{} ms", ms(frame)), p.does);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::filled;
    use crate::script::{Button as Mouse, Step};

    #[test]
    fn only_a_real_object_argument_links_to_the_world() {
        for id in ["0xe3d00161", "vehicle.e3d00161", "player.0"] {
            assert!(object_argument("object_a", id));
            assert!(!object_argument("arg0", id));
        }
        for id in ["", "nothing", "0x00000000", "0xffffffff", "player.", "0xg3d00161"] {
            assert!(!object_argument("object_b", id));
        }
    }

    #[test]
    fn the_kept_hitch_selects_its_frame_and_removal_can_be_undone() {
        filled("profiler-kept-hitch", |h, app| {
            let click = |name: &str| Step::Click(name.to_owned(), Mouse::Left);
            h.step(app, &Step::Key(Key::K, 1)).unwrap();
            h.frames(app, 3).unwrap();
            assert!(matches!(app.profiler.shown, Shown::Kept(_)));
            assert!(h.scene.find("###profiler-fact-hitches").is_ok());
            h.step(app, &click("###frame-hitch-40")).unwrap();
            h.frames(app, 3).unwrap();
            assert_eq!(app.profiler.picked, Some(40));
            assert!(h.scene.find("###profiler-part-call-havok_agent_collide").is_ok());
            assert!(h.scene.find("###frame-tag").is_ok());
            h.step(app, &click("##recordings-delete")).unwrap();
            h.frames(app, 3).unwrap();
            assert_eq!(app.profiler.shown, Shown::Live);
            assert!(h.scene.find("###profiler-fact-hitches").is_err());
            h.step(app, &click("##recordings-undo")).unwrap();
            h.frames(app, 3).unwrap();
            assert!(matches!(app.profiler.shown, Shown::Kept(_)));
            assert_eq!(app.profiler.picked, Some(40));
            assert!(h.scene.find("###frame-go").is_ok());
        });
    }
}
