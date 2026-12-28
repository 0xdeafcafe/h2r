//! Game > Inspect > Profiler (docs/apps/studio/design/profiler.md): the
//! running game's frames as they come, what took the time in one, and the
//! recordings kept of them. The document is one of three views: the frames
//! ([`frames`]), one frame's drawing and what the game holds
//! ([`drawing`]). The panes are in [`side`].
//!
//! What it shows is the app's (`app::profiler`), which `profiler.*` works
//! on too.

mod drawing;
mod frames;
mod side;
#[cfg(test)]
mod tests;

use std::time::Instant;

use dear_imgui_rs::{Key, Ui};
use perf_recording::costs::Kind;

use super::model::free;
use crate::app::profiler::{Against, Line, Profiler as State, Reader, Shown, View};
use crate::app::shell::{LinkPage, Page};
use crate::app::{App, frame};
use crate::ui::interact;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, feedback, form, tabs, touch};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};


const AGAINST_W: f32 = size::PROFILER_AGAINST;
const LINE_W: f32 = size::FACT_LABEL[0];

const VIEWS: [(&str, &str); 3] = [
    ("Frames", "How long each frame took, and what took the time (1)"),
    ("Drawing", "One frame's passes: draws, triangles and pictures (2)"),
    ("Memory", "What the game, its pictures and its threads hold (3)"),
];

/// A key of the screen and what it does. Its tools and its tooltips name
/// the same ones.
const KEYS: [(Key, Does); 17] = [
    (Key::R, Does::Record),
    (Key::H, Does::Hold),
    (Key::K, Does::Keep),
    (Key::G, Does::Good),
    (Key::A, Does::Against),
    (Key::L, Does::Line),
    (Key::S, Does::Sample),
    (Key::D, Does::Look),
    (Key::O, Does::Open),
    (Key::J, Does::Go),
    (Key::C, Does::Kind),
    (Key::Key1, Does::View(View::Frames)),
    (Key::Key2, Does::View(View::Drawing)),
    (Key::Key3, Does::View(View::Memory)),
    (Key::Comma, Does::Hitch { back: true }),
    (Key::Period, Does::Hitch { back: false }),
    (Key::Escape, Does::Leave),
];

/// Something the screen does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Record,
    Hold,
    Keep,
    Good,
    Against,
    Line,
    Sample,
    Look,
    Open,
    /// To the object of the costliest call of the picked frame.
    Go,
    Kind,
    View(View),
    Hitch { back: bool },
    /// The picked frame, then the kept recording.
    Leave,
}

fn run(app: &mut App, does: Does) {
    let now = Instant::now();
    let p = &mut app.profiler;
    let done = match does {
        Does::Record if p.recording(now).is_some() => p.stop().map(|_| ()),
        Does::Record => p.record(now),
        Does::Hold => {
            p.hold(!p.held());
            Ok(())
        }
        Does::Keep => p.keep_last().map(|_| ()),
        Does::Good => {
            let is = matches!(&p.shown, Shown::Kept(id) if p.files.is_good(id));
            p.mark_good(!is)
        }
        Does::Against => {
            p.hold_against(if p.against == Against::Nothing { Against::Good } else { Against::Nothing });
            Ok(())
        }
        Does::Line => {
            let n = Line::ALL.iter().position(|l| *l == p.line).unwrap_or(0);
            p.line = Line::ALL[(n + 1) % Line::ALL.len()];
            Ok(())
        }
        Does::Sample => {
            p.sample = !p.sample;
            Ok(())
        }
        Does::Look => look(p),
        Does::Open => {
            open(p, false);
            Ok(())
        }
        Does::Go => go(p),
        Does::Kind => {
            let n = Kind::ALL.iter().position(|k| *k == p.list()).unwrap_or(0);
            p.kind = Some(Kind::ALL[(n + 1) % Kind::ALL.len()]);
            Ok(())
        }
        Does::View(view) => {
            p.view = view;
            Ok(())
        }
        Does::Hitch { back } => match p.next_hitch(back) {
            Some(n) => {
                p.pick(Some(n));
                Ok(())
            }
            None => Err(if back { "No hitch before it" } else { "No hitch after it" }.to_owned()),
        },
        Does::Leave => {
            if p.picked.is_some() {
                p.pick(None);
            } else {
                p.show(Shown::Live);
            }
            Ok(())
        }
    };
    if let Err(why) = done {
        app.info(crate::plain::told(&why));
    }
}

/// Ask for one frame's drawing.
fn look(p: &mut State) -> Result<(), String> {
    if !p.paired() {
        return Err("no game is running: Play starts one".into());
    }
    p.show(Shown::Live);
    p.view = View::Drawing;
    p.look_at_drawing();
    Ok(())
}

/// Go to the object the longest call of the picked frame was given.
fn go(p: &mut State) -> Result<(), String> {
    let number = p.picked.ok_or("Pick a frame first")?;
    let calls = p.showing().and_then(|r| r.frame(number)).and_then(|f| f.sim.as_ref()).map(|s| s.calls.as_slice()).unwrap_or_default();
    let object = calls.iter().find_map(|c| c.given.iter().find(|(k, w)| crate::app::profiler::object_argument(k, w)));
    let object = object.map(|(_, word)| word.clone()).ok_or("No call of this frame names an object")?;
    p.jump = Some(crate::app::profiler::Jump { object, tag: false });
    Ok(())
}

/// Open a recording from anywhere, or a bench's folder.
fn open(p: &mut State, folder: bool) {
    let ask = crate::ui::file_dialog::FileDialog::new();
    let picked = if folder {
        ask.set_title("Open the folder of a lab bench").pick_folder()
    } else {
        ask.set_title("Open a recording").add_filter("Recording, table of frames or trace", &[perf_recording::file::ENDING, "csv", "json"]).pick_file()
    };
    if let Some(path) = picked {
        let id = p.files.open_elsewhere(&path);
        p.show(Shown::Kept(id));
    }
}

/// Milliseconds as the page writes them.
fn ms(v: f64) -> String {
    if v >= 100.0 { format!("{v:.0}") } else if v >= 10.0 { format!("{v:.1}") } else { format!("{v:.2}") }
}

fn bytes(n: u64) -> String {
    crate::play::engine::live::bytes(n)
}

/// A count with its thousands apart.
fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(d);
    }
    out
}

#[derive(Default)]
pub(in crate::ui) struct Profiler {
    frames: frames::Frames,
    find_reference: String,
    drawing: drawing::Drawing,
    side: side::Side,
}

impl Profiler {
    fn keys(&mut self, cx: &mut Cx<'_, '_>, document: bool) {
        let ui = cx.ui;
        let io = ui.io();
        if !cx.focused || !free(ui) || io.key_ctrl() || io.key_super() || io.key_alt() {
            return;
        }
        for (key, does) in KEYS {
            if ui.is_key_pressed(key) {
                run(cx.app, does);
            }
        }
        if document && cx.app.profiler.view == View::Frames {
            self.frames.steps(ui, cx.app);
        }
    }

    fn record_tools(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, app) = (cx.ui, &mut *cx.app);
        let on = app.profiler.view as usize;
        if let Some(n) = tabs::switch(ui, "profiler-view", &VIEWS, on) {
            app.profiler.view = View::ALL[n];
        }
        bar::gap(ui);
        let now = Instant::now();
        let running = app.profiler.recording(now);
        let nothing = (!app.profiler.paired()).then_some("No game is running: Play starts one");
        let (icon, name, does) = match running {
            Some(_) => (Icon::Stop, "Stop", "Ends the recording, keeps it and shows it"),
            None => (Icon::Record, "Record", "Records the game's frames until it is pressed again, for two minutes at most"),
        };
        let mut asked = None;
        if Tool::new("profiler-record", icon, name, does).key(Bound::Own("R")).on(running.is_some()).off(nothing.filter(|_| running.is_none())).show(ui) {
            asked = Some(Does::Record);
        }
        bar::next(ui);
        let does = "Asks the game which functions ran while it records, for the list by crate. Only a build made to be profiled can say";
        if Tool::new("profiler-sample", Icon::Profile, "Sample functions", does).key(Bound::Own("S")).switch(app.profiler.sample).show(ui) {
            asked = Some(Does::Sample);
        }
        if let Some(t) = running {
            bar::next(ui);
            bar::said(ui, &format!("Recording, {} s", t.as_secs()));
        }
        bar::gap(ui);
        let live = app.profiler.shown == Shown::Live;
        let away = (!live).then_some("A kept recording is shown");
        let no_frames = away.or_else(|| app.profiler.live().frames.is_empty().then_some("No frames to keep yet"));
        let held = app.profiler.held();
        let (icon, does) = if held { (Icon::Play, "Lets the strip go on") } else { (Icon::Pause, "Stops the strip where it is, and stops asking the game") };
        if Tool::new("profiler-hold", icon, "Hold", does).key(Bound::Own("H")).switch(held).off(away).show(ui) {
            asked = Some(Does::Hold);
        }
        bar::next(ui);
        if Tool::new("profiler-keep", Icon::Save, "Keep these frames", "Keeps the last 30 seconds as a recording").key(Bound::Own("K")).off(no_frames).show(ui) {
            asked = Some(Does::Keep);
        }
        bar::next(ui);
        if Tool::new("profiler-open", Icon::Open, "Open a recording", "A recording, a bench's table of frames, or a trace").key(Bound::Own("O")).show(ui) {
            asked = Some(Does::Open);
        }
        bar::next(ui);
        if Tool::new("profiler-look", Icon::Eyedrop, "Look at one frame", "Asks the game for the next frame's passes and draws").key(Bound::Own("D")).off(nothing).show(ui) {
            asked = Some(Does::Look);
        }
        if let Some(does) = asked {
            run(app, does);
        }
    }

    fn against_tools(&mut self, cx: &mut Cx<'_, '_>, labels: bool) {
        let (ui, app) = (cx.ui, &mut *cx.app);
        let kept = matches!(app.profiler.shown, Shown::Kept(_));
        let good = matches!(&app.profiler.shown, Shown::Kept(id) if app.profiler.files.is_good(id));
        let does = "Use this recording as the reference for this level";
        let off = (!kept).then_some("Keep a recording first").or_else(|| app.profiler.showing().and_then(|r| r.map()).is_none().then_some("Only a recording of one level can be its reference"));
        if Tool::new("profiler-good", Icon::Star, "Last good", does).key(Bound::Own("G")).switch(good).off(off).show(ui) {
            run(app, Does::Good);
        }
        bar::next(ui);
        if labels {
            bar::word(ui, "Against");
        }
        let p = &mut app.profiler;
        let shown = match &p.against {
            Against::Good => p.against_id().and_then(|id| p.files.entry(&id))
                .map_or_else(|| "Last good".to_owned(), |e| e.head.name.clone()),
            Against::Nothing => "No comparison".to_owned(),
            Against::Kept(id) => p.files.entry(id).map(|e| e.head.name.clone()).unwrap_or_else(|| "No comparison".into()),
        };
        let tip = Tip::new("Compare with", "Compare each cost with the same cost in another recording").key(Bound::Own("A"));
        Combo::new("profiler-against", tip, &shown, AGAINST_W).bar().list(ui, || {
            use crate::ui::kit::menu::MenuRow;
            for (id, name, what) in [("good", "Last good for this level", Against::Good), ("none", "No comparison", Against::Nothing)] {
                if MenuRow::new(id, name).does("Sets the comparison for this recording").radio(p.against == what).show(ui) {
                    p.hold_against(what);
                }
            }
            if p.files.list().len() > 5 {
                crate::ui::kit::field::search(ui, "reference", Tip::new("Find a reference", "Searches recordings by name or level"),
                    "Recording or level", &mut self.find_reference, size::SCREEN_STRIP[1]);
            } else {
                self.find_reference.clear();
            }
            let find = self.find_reference.trim().to_lowercase();
            let mut reference = None;
            for e in p.files.list() {
                let name = &e.head.name;
                let map = e.head.map.as_deref().unwrap_or("");
                if !name.to_lowercase().contains(&find) && !map.to_lowercase().contains(&find) {
                    continue;
                }
                let same = matches!(&p.shown, Shown::Kept(id) if *id == e.id);
                let on = matches!(&p.against, Against::Kept(id) if *id == e.id);
                let does = format!("Compare the current costs with {name}");
                if MenuRow::new(&format!("reference-{}", e.id), name).does(&does).radio(on).off(same.then_some("This recording is already open")).show(ui) {
                    reference = Some(Against::Kept(e.id.clone()));
                }
            }
            if let Some(what) = reference {
                p.hold_against(what);
            }
        });
        bar::next(ui);
        if labels {
            bar::word(ui, "Line");
        }
        let words = Line::ALL.map(|l| format!("{} fps", l.fps()));
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let on = Line::ALL.iter().position(|l| *l == p.line).unwrap_or(1);
        let tip = Tip::new("Line", "A frame longer than this is gold").key(Bound::Own("L"));
        if let Some(n) = Combo::new("profiler-line", tip, words[on], LINE_W).bar().choose(ui, &words, on) {
            p.line = Line::ALL[n];
        }
    }
}

/// A row of plain words over the document, and where to go on.
fn words_row(ui: &Ui, area: Area, words: &str, ink: [f32; 4]) {
    paint_words(ui, area.pad(Pad::sides(space::EDGE, 0.0)), words, ink);
}

fn paint_words(ui: &Ui, area: Area, words: &str, ink: [f32; 4]) {
    let ([x, y], _) = area.corners();
    touch::text(ui, &crate::theme::paint(), x, y, area.height(), area.width(), ink, &crate::plain::shown(words));
}

/// A band that folds what is under it, and `body` while it is open.
fn part(ui: &Ui, id: &str, words: &str, note: &str, open: &mut bool, body: impl FnOnce()) {
    form::band(ui, id, words, note, open);
    if *open {
        body();
    }
}

impl Screen for Profiler {
    fn id(&self) -> &'static str {
        "profiler"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Profiler)
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = vec![
            Pane::new("recordings", "Recordings", Icon::Record, Place::Left),
            Pane::new("frame", "Frame", Icon::Clock, Place::Right).size(size::GAME_INSPECTOR),
            Pane::new("hitches", "Hitches", Icon::Warning, Place::Right).size(size::GAME_INSPECTOR),
        ];
        if app.profiler.view == View::Frames && app.profiler.showing().is_some_and(|r| !r.frames.is_empty()) {
            panes.push(Pane::new("costs", "Costs", Icon::Profile, Place::Foot).size(size::COSTS_PANE));
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("recordings"),
            Place::Right => Some("frame"),
            Place::Foot => Some("costs"),
            _ => None,
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let n = match id {
            "recordings" => app.profiler.files.list().len(),
            "hitches" => app.profiler.hitches_seen(),
            _ => 0,
        };
        (n > 0).then(|| n.to_string())
    }

    fn pane_title(&self, _app: &App, id: &str) -> Option<String> {
        (id == "costs").then(|| "What took the time".into())
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.keys(cx, id == "costs");
        if id == "costs" {
            self.frames.costs(cx);
        } else {
            self.side.draw(id, cx);
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let controls = size::TOOL + AGAINST_W + LINE_W + 2.0 * bar::NEXT;
        let words: f32 = ["Against", "Line"].iter().map(|s| cx.ui.calc_text_size(s)[0].ceil() + 2.0 * space::icon()).sum();
        let labels = cx.room[0] >= controls + words + tabs::switch_width(cx.ui, &VIEWS) + size::TOOL + bar::GAP;
        let right = controls + if labels { words } else { 0.0 };
        bar::tools(cx.ui, "profiler-more", cx.room[0], right, |end, _| match end {
            bar::End::Left => self.record_tools(cx),
            bar::End::Right => self.against_tools(cx, labels),
        });
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        cx.app.profiler.look(Instant::now());
        self.keys(cx, true);
        let (ui, room) = (cx.ui, cx.room);
        let p = &cx.app.profiler;
        let empty = p.showing().is_none_or(|r| r.frames.is_empty()
            && (p.view == View::Frames || (r.memory.is_empty() && r.drawing.is_none())));
        if !empty {
            return match p.view {
                View::Frames => self.frames.draw(cx),
                View::Drawing => self.drawing.passes(cx),
                View::Memory => self.drawing.held(cx),
            };
        }
        if matches!(p.shown, Shown::Kept(_)) && p.showing().is_some() {
            feedback::empty(ui, "profiler-no-times", Icon::Profile, "No frame times in this recording",
                "Choose Drawing or Memory to see other measurements, or open another recording.", None, room);
        } else if matches!(p.shown, Shown::Kept(_)) {
            feedback::empty(ui, "profiler-reading", Icon::Clock, "Reading the recording", "", None, room);
        } else if let Some(why) = p.trouble(Reader::Frames) {
            feedback::empty(ui, "profiler-trouble", Icon::Warning, "The game does not say", &crate::plain::told(why), None, room);
        } else if p.paired() {
            let act = p.held().then_some(("Resume", "Read frames from the game again"));
            if feedback::empty(ui, "profiler-waiting", Icon::Clock, "Waiting for the first frames", "The game needs to be playing to send frames.", act, room) {
                cx.app.profiler.hold(false);
            }
        } else {
            let act = Some(("Open a recording", "Open a recording, a table of frames or a trace", Bound::Own("O")));
            let hint = "Press Play to measure the game live, or open a saved recording to compare frame times.";
            if feedback::empty_keyed(ui, "profiler-no-game", Icon::Profile, "Find slow frames", hint, act, room) {
                open(&mut cx.app.profiler, false);
            }
        }
    }

    fn status(&self, app: &App) -> Status {
        let p = &app.profiler;
        let mut cells = Vec::new();
        if let Some(r) = p.showing().filter(|r| !r.frames.is_empty()) {
            let kept = frame::plural(r.frames.len(), "frame", "frames");
            cells.push(Cell { id: "frames", words: format!("{kept} kept"), does: "How many frames are here", acts: false });
            let missed = if r.missed() == 0 { "No frames missed".to_owned() } else { format!("{} missed", frame::plural(r.missed() as usize, "frame", "frames")) };
            let does = "Frames between two reads of the game. Their times are not known, and none is made up";
            cells.push(Cell { id: "missed", words: missed, does, acts: false });
        }
        if p.held() && p.shown == Shown::Live {
            cells.push(Cell { id: "held", words: "Held".into(), does: "The strip stands still. Press to let it go on", acts: true });
        }
        if let Shown::Kept(id) = &p.shown
            && let Some(e) = p.files.entry(id)
        {
            cells.push(Cell { id: "live", words: e.head.name.clone(), does: "A kept recording is shown. Press to go back to the running game", acts: true });
        }
        let hint = match (p.view, p.picked) {
            _ if p.showing().is_none_or(|r| r.frames.is_empty()) && !p.paired() => "O opens a recording, a CSV table of frames or a JSON trace.",
            (View::Frames, None) => "Double-click a cost to see its longest frame. Comma and full stop move between hitches.",
            (View::Frames, Some(_)) => "Esc lets the frame go. J goes to the object its costliest call was given.",
            (View::Drawing, _) => "D asks the game for the next frame.",
            (View::Memory, _) => "Read once a second while the page shows.",
        };
        Status { hint: hint.into(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "held" => cx.app.profiler.hold(false),
            "live" => cx.app.profiler.show(Shown::Live),
            _ => {}
        }
    }
}
