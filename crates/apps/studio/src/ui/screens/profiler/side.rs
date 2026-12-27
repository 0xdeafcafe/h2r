//! The panes round the frames: the recordings kept, what ran in the picked
//! frame, the hitches seen, and what runs beside the game.

use std::time::Instant;

use dear_imgui_rs::{Key, Ui};
use perf_recording::{Frame, Hitch, Part};

use super::{Does, bytes, count, ms, open, part, run};
use crate::app::App;
use crate::app::films::date_line;
use crate::app::profiler::{Against, Entry, Jump, Shown, an_object};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, feedback, row, touch};
use crate::ui::shell::Cx;

/// The parts a frame lists of each kind.
const LISTED: usize = 8;

pub(super) struct Side {
    /// The recording being renamed and its new name; whether the field has
    /// had the keyboard yet.
    rename: Option<(String, String, bool)>,
    /// The hitch picked, by when it was seen and its frame's number.
    hitch: Option<(u64, u64)>,
    open: [bool; 4],
}

impl Default for Side {
    fn default() -> Self {
        Self { rename: None, hitch: None, open: [true; 4] }
    }
}

/// A name and what it is, on a line.
fn fact(ui: &Ui, id: &str, name: &str, value: &str, does: &str) {
    row::Row::new(&format!("profiler-fact-{id}"), name).list().note(value).does(does).show(ui);
}

/// `parts`, each with how long it took, and the objects its longest call
/// was given to go to.
fn parts(ui: &Ui, app: &mut App, group: &str, parts: &[Part]) {
    for p in parts.iter().take(LISTED) {
        let id = format!("profiler-part-{group}-{}", p.name);
        let calls = if p.calls > 1 { format!("{} calls, ", p.calls) } else { String::new() };
        let note = format!("{calls}{} ms", ms(p.ms));
        let object = p.given.iter().find(|(k, _)| an_object(k)).map(|(_, word)| word.clone());
        let longest = p.max_ms.map(|m| format!("Its longest call took {} ms", ms(m))).unwrap_or_default();
        let given: Vec<String> = p.given.iter().map(|(k, w)| format!("{k} {w}")).collect();
        let does = match (longest.is_empty(), given.is_empty()) {
            (false, false) => format!("{longest}, given {}", given.join(", ")),
            (false, true) => longest,
            _ => "It ran in this frame".to_owned(),
        };
        let row = row::Row::new(&id, &p.name).list().note(&note).does(&does);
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

impl Side {
    pub(super) fn draw(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "recordings" => self.recordings(cx),
            "hitches" => self.hitches(cx),
            "beside" => self.beside(cx),
            _ => {
                let p = &cx.app.profiler;
                match p.picked.and_then(|n| p.showing()?.frame(n)).cloned() {
                    Some(f) => {
                        let room = cx.room;
                        self.frame(cx, &f, room);
                    }
                    None => {
                        feedback::empty(cx.ui, "profiler-no-frame", Icon::Clock, "No frame is picked", "Press one in the strip", None, cx.room);
                    }
                }
            }
        }
    }

    // ---- recordings ------------------------------------------------------

    fn recordings(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, [w, h]) = (cx.ui, cx.room);
        let shown = match &cx.app.profiler.shown {
            Shown::Kept(id) => Some(id.clone()),
            Shown::Live => None,
        };
        let none = shown.is_none().then_some("Pick a recording first");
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
            }
            bar::End::Right => {
                if Tool::new("recordings-delete", Icon::Delete, "Delete", "Deletes the recording shown").key(Bound::Own("Delete")).off(none).show(ui) {
                    delete.clone_from(&shown);
                }
            }
        });
        let list: Vec<Entry> = cx.app.profiler.files.list().to_vec();
        touch::scroll(ui, "##profiler-recordings", [w, (h - size::PANE_TOOLS).max(1.0)], || {
            let live = if cx.app.profiler.paired() { "live" } else { "not running" };
            let row = row::Row::new("recording-live", "The running game").list().icon(Icon::Link).selected(shown.is_none(), cx.focused);
            if row.note(live).does("Its last 30 seconds").show(ui).clicked {
                cx.app.profiler.show(Shown::Live);
            }
            for e in &list {
                self.recording(cx, e, shown.as_deref() == Some(e.id.as_str()), &mut delete);
            }
        });
        if let Some(id) = delete
            && let Err(why) = cx.app.profiler.delete(&id)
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
        let good = app.profiler.files.is_good(&e.id);
        let against = app.profiler.against == Against::Kept(e.id.clone());
        let fps = e.head.spread.map_or_else(String::new, |s| format!("{:.0} fps", s.fps()));
        let map = e.head.map.as_deref().unwrap_or("no level");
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
            if MenuRow::new("recording-against", "Hold the others against it").does("Every cost is put beside this one's").icon(Icon::Measure).mark(against).show(ui) {
                app.profiler.hold_against(if against { Against::Good } else { Against::Kept(e.id.clone()) });
            }
            menu::rule(ui);
            if MenuRow::new("recording-rename", "Rename").does("Gives it another name").key(Bound::Own("F2")).off(away).show(ui) {
                rename = true;
            }
            if MenuRow::new("recording-delete", "Delete").does("Deletes it from this Mac").icon(Icon::Delete).key(Bound::Own("Delete")).danger().show(ui) {
                *delete = Some(e.id.clone());
            }
        }
        if rename {
            self.rename = Some((e.id.clone(), e.head.name.clone(), false));
        }
    }

    /// The field its new name is typed in, in its row's place.
    fn named(&mut self, cx: &mut Cx<'_, '_>, e: &Entry) -> bool {
        let ui = cx.ui;
        let Some((_, name, begun)) = self.rename.as_mut().filter(|(id, ..)| *id == e.id) else { return false };
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0];
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        if !*begun {
            ui.set_keyboard_focus_here();
        }
        TextField::new("recording-name", Tip::new("Name", "Return keeps it").key(Bound::Own("Return")), "Name", w - 2.0 * space::EDGE).show(ui, name);
        let left = *begun && !ui.is_item_active();
        *begun |= ui.is_item_active();
        touch::end_at(ui, [x, y + size::ROW]);
        if left {
            let name = std::mem::take(name);
            self.rename = None;
            if let Err(why) = cx.app.profiler.files.rename(&e.id, &name) {
                cx.app.info(why);
            }
        }
        true
    }

    // ---- a frame ---------------------------------------------------------

    fn frame(&mut self, cx: &mut Cx<'_, '_>, f: &Frame, room: [f32; 2]) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let [time, tick, calls, counts] = &mut self.open;
        touch::scroll(ui, "##profiler-frame", room, || {
            part(ui, "frame-time", &format!("Frame {}", f.number), &format!("{} ms", ms(f.ms)), time, || {
                if let Some(busy) = f.busy_ms {
                    fact(ui, "busy", "Worked", &format!("{} ms", ms(busy)), "The frame less the time it was held back to keep its rate");
                }
                if let Some(map) = &f.map {
                    fact(ui, "map", "Level", map, "The level it was drawn in");
                }
                for cause in &f.causes {
                    fact(ui, &format!("cause-{cause}"), &cause.replace('_', " "), "blamed", "What the game's own rules blame for a long frame");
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
                part(ui, "frame-calls", "Calls", "the 8 longest", calls, || {
                    parts(ui, app, "call", &sim.calls);
                    parts(ui, app, "copy", &sim.copies);
                });
            }
            if !f.counts.is_empty() {
                part(ui, "frame-counts", "Counts", "", counts, || {
                    for (name, n) in &f.counts {
                        fact(ui, name, &name.replace('_', " "), &count(*n), "The game's own count for this frame");
                    }
                });
            }
        });
    }

    // ---- hitches ---------------------------------------------------------

    fn hitches(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, [w, h]) = (cx.ui, cx.room);
        let mut all = cx.app.profiler.hitches();
        all.reverse();
        if all.is_empty() {
            let hint = "One is a frame twice as long as those before it, and 8 ms longer";
            feedback::empty(ui, "profiler-no-hitches", Icon::Done, "No hitch", hint, None, [w, h]);
            return;
        }
        let live = cx.app.profiler.shown == Shown::Live;
        bar::pane_tools(ui, w, size::TOOL, |end| match end {
            bar::End::Left => {
                for (id, icon, name, back, key) in [("hitch-before", Icon::Back, "The hitch before", true, ","), ("hitch-after", Icon::Forward, "The hitch after", false, ".")] {
                    if Tool::new(id, icon, name, "Picks it in the strip").key(Bound::Own(key)).show(ui) {
                        run(cx.app, Does::Hitch { back });
                    }
                    bar::next(ui);
                }
            }
            bar::End::Right => {
                let off = (!live).then_some("These are the recording's own");
                if Tool::new("hitch-clear", Icon::Delete, "Forget them", "Empties the list").off(off).show(ui) {
                    cx.app.profiler.clear_hitches();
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
                    if p.showing().is_some_and(|r| r.frame(hitch.frame.number).is_some_and(|f| *f == hitch.frame)) {
                        p.pick(Some(hitch.frame.number));
                    }
                }
            }
        });
        if let Some(hitch) = picked {
            self.frame(cx, &hitch.frame, [w, left - list]);
        }
    }

    // ---- beside ----------------------------------------------------------

    fn beside(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, [w, h]) = (cx.ui, cx.room);
        if cx.app.profiler.beside.is_empty() {
            let hint = if cx.app.profiler.wants(Instant::now()) { "Measured once a second" } else { "Measured while the strip runs" };
            feedback::empty(ui, "profiler-no-beside", Icon::Layers, "Nothing measured yet", hint, None, [w, h]);
            return;
        }
        let not = || "not measured".to_owned();
        touch::scroll(ui, "##profiler-beside", [w, h], || {
            for p in &cx.app.profiler.beside {
                row::group(ui, p.name);
                let id = |what: &str| format!("{}-{what}", p.name);
                fact(ui, &id("frame"), "A frame", &p.frame_ms.map_or_else(not, |v| format!("{} ms", ms(v))), p.does);
                fact(ui, &id("fps"), "Frames a second", &p.fps.map_or_else(not, |v| format!("{v:.0}")), "How many it drew");
                fact(ui, &id("cpu"), "Processor", &p.cpu.map_or_else(not, |v| format!("{v:.0}% of one core")), "Over all its threads");
                fact(ui, &id("memory"), "Memory", &p.bytes.map_or_else(not, bytes), "What the system counts as its own");
            }
        });
    }
}
