//! A voice (docs/apps/studio/design/voice.md): the voices at the left
//! ([`voices`]), and of the one in front its lines, with a new one over
//! them ([`say`], [`lines`]), the steps that make it ready
//! ([`setup`]), or what it learns from and how it came out ([`teach`]).
//! What is set about the line or the voice is at the right ([`side`]).
//!
//! It draws what `app::voice_lines`, `app::voice_takes` and
//! `app::voice_setup` know, and every press is one of their calls, which
//! the socket has too (`voice.*`, `voice.newline.*`).

mod lines;
mod say;
mod setup;
mod side;
mod teach;
mod voices;

use dear_imgui_rs::{Key, PopupQueryFlags, Ui};

use crate::app::new_line::Draft;
use crate::app::shell::Page;
use crate::app::voice_batch::RowState;
use crate::app::voice_lines::Pick;
use crate::app::voice_takes::engine_of;
use crate::app::voices::Pane as Shows;
use crate::app::{Action, App, Doc};
use crate::theme::Paint;
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback;
use crate::ui::kit::field;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::keys as kit_keys;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::fill;
use crate::ui::kit::{bar, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};
use crate::voice::{Engine, VoiceError};

const VOICES: &str = "voices";
const PROPERTIES: &str = "properties";

const SHOWS: [(&str, &str); 3] = [
    ("Lines", "What the voice says, and new lines for it (1)"),
    ("Set up", "How the voice stands, and what it needs to say new lines (2)"),
    ("Teach", "The lines it learns from, and how it came out (3)"),
];
const PANES: [Shows; 3] = [Shows::Lines, Shows::Setup, Shows::Teach];
const FILTER: &str = "##voice-filter-list";
const FIND_W: f32 = size::LEFT.1[0];
const STOP_W: f32 = size::VALUE_ROW_NUMBER;
/// The room at the page's sides.
const MARGIN: f32 = size::DIALOG_INSET;

/// Whether the keyboard is the voice's.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    app.front_page() == Page::Doc(Doc::Voice) && interact::focused() != Some(interact::Panel::Library)
}

/// The draft the page shows for `voice`: the open one, when it is its.
fn draft<'a>(app: &'a App, voice: &str) -> Option<&'a Draft> {
    let nl = &app.voices.new_lines;
    nl.open.and_then(|id| nl.draft(id)).filter(|d| d.character.as_deref() == Some(voice))
}

/// The same to change: a new one when there is none.
fn draft_mut<'a>(app: &'a mut App, voice: &str) -> Option<&'a mut Draft> {
    let id = match draft(app, voice) {
        Some(d) => d.id,
        None => match app.new_line_start(None, Some(voice), "", "") {
            Ok(id) => id,
            Err(e) => {
                app.error(e.readable());
                return None;
            }
        },
    };
    app.voices.new_lines.draft_mut(id)
}

/// Why something was refused, on the status line.
fn tell<T>(app: &mut App, done: Result<T, VoiceError>) -> Option<T> {
    match done {
        Ok(v) => Some(v),
        Err(e) => {
            app.error(e.readable());
            None
        }
    }
}

fn said<T>(app: &mut App, done: Result<T, String>) -> Option<T> {
    done.map_err(|e| app.error(e)).ok()
}

/// `4.3 s`.
fn secs(ms: u64) -> String {
    format!("{:.1} s", ms as f64 / 1000.0)
}

/// A waveform of `loud`, a bar for each, between `a` and `b`. What was
/// heard of it, `along` from 0 to 1, is lit.
fn wave(dl: &Paint, a: [f32; 2], b: [f32; 2], loud: &[u8], along: Option<f32>) {
    wave_in(dl, a, b, loud, along, t::DIM);
}

/// [`wave`] in the colour `ink`.
fn wave_in(dl: &Paint, a: [f32; 2], b: [f32; 2], loud: &[u8], along: Option<f32>, ink: [f32; 4]) {
    let (w, h) = (b[0] - a[0], b[1] - a[1]);
    if loud.is_empty() || w < 4.0 {
        return;
    }
    let step = w / loud.len() as f32;
    let mid = (a[1] + b[1]) * 0.5;
    for (i, v) in loud.iter().enumerate() {
        let x = a[0] + step * i as f32;
        let tall = (f32::from(*v) / 255.0 * h * 0.5).max(0.5);
        let lit = along.is_some_and(|at| (i as f32 + 0.5) / (loud.len() as f32) <= at);
        fill(dl, [x, mid - tall], [x + (step - 1.0).max(1.0), mid + tall], if lit { t::ACCENT_HOVER } else { ink });
    }
}

/// Something the page plays.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sound {
    Take(u64, usize),
    Line(Pick),
    /// A real line, and then this take.
    Beside(u64, usize),
    /// A line it learns from.
    Learns(String),
    /// One of the three lines as it was said after a step, and whether the
    /// real line goes before it.
    Point(u64, usize, bool),
}

/// What the page plays now.
#[derive(Default)]
struct Ears {
    now: Option<Sound>,
}

impl Ears {
    fn follow(&mut self, app: &App) {
        if self.now.is_some() && !app.sound_state().playing {
            self.now = None;
        }
    }

    fn on(&self, what: &Sound) -> bool {
        self.now.as_ref() == Some(what)
    }

    /// How far `what`, `ms` long, was heard.
    fn along(&self, app: &App, what: &Sound, ms: u64) -> Option<f32> {
        self.on(what).then(|| app.sound_state().position_ms as f32 / ms.max(1) as f32)
    }

    /// Plays `what`, or stops it when it plays.
    fn press(&mut self, app: &mut App, voice: &str, what: Sound) {
        if self.on(&what) {
            app.sound_stop();
            self.now = None;
            return;
        }
        let done = match &what {
            Sound::Take(draft, n) => app.new_line_play(*draft, *n),
            Sound::Line(pick) => app.voice_play(voice, pick),
            Sound::Beside(draft, n) => app.voice_compare(*draft, *n, None).map(drop),
            Sound::Learns(id) => app.voice_taught_play(voice, id),
            Sound::Point(step, n, real) => app.voice_sample_play(voice, *step, *n, *real),
        };
        self.now = said(app, done).map(|()| what);
    }
}

#[derive(Default)]
pub(super) struct Voice {
    voices: voices::Voices,
    say: say::Say,
    lines: lines::Lines,
    setup: setup::Steps,
    teach: teach::Teach,
    side: side::Side,
    ears: Ears,
    /// The voice drawn last.
    shown: String,
    status: Status,
}

fn pressed(ui: &Ui, key: Key) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

/// Say the line: the takes that are asked for.
fn say_it(app: &mut App, voice: &str) {
    let Some(id) = draft(app, voice).map(|d| d.id) else {
        app.info("Type the line first");
        return;
    };
    let done = app.new_line_generate(id, None, None);
    // The takes are in front now, not a row of the list.
    app.voices.view.picked = None;
    tell(app, done);
}

/// Start another line of `voice`. The one that was open waits in the list.
fn another(app: &mut App, voice: &str) {
    app.voices.pane = Shows::Lines;
    // One with nothing in it is the new line.
    if draft(app, voice).is_some_and(|d| d.text.is_empty() && d.takes.is_empty()) {
        return;
    }
    let done = app.new_line_start(None, Some(voice), "", "");
    tell(app, done);
}

/// Keep the take in front: it goes into the package.
fn keep(cx: &mut Cx<'_, '_>, draft: u64, take: usize) {
    cx.actions.push(Action::KeepNewLine { draft, take });
}

/// Stops the takes that wait or are said, then what plays.
fn stop(app: &mut App) {
    if app.takes_left() > 0 {
        app.new_line_stop(None);
    } else {
        app.sound_stop();
    }
}

impl Voice {
    /// The page's keys (`app::shortcuts`, "Voice").
    fn keys(&mut self, cx: &mut Cx<'_, '_>, voice: &str) {
        let ui = cx.ui;
        let io = ui.io();
        let away = ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP) || cx.app.pairing.input.captured() || cx.studio.viewport.modal.is_some();
        if away || !has_keys(cx.app) || io.key_alt() {
            return;
        }
        let lines = cx.app.voices.pane == Shows::Lines;
        if io.key_super() || io.key_ctrl() {
            // The words may still be typed in.
            if lines && pressed(ui, Key::Enter) {
                say_it(cx.app, voice);
            }
            return;
        }
        if io.want_text_input() || ui.is_any_item_active() || io.key_shift() {
            return;
        }
        for (key, to) in [(Key::Key1, Shows::Lines), (Key::Key2, Shows::Setup), (Key::Key3, Shows::Teach)] {
            if pressed(ui, key) {
                cx.app.voices.pane = to;
            }
        }
        if pressed(ui, Key::Escape) {
            stop(cx.app);
        }
        if pressed(ui, Key::N) {
            another(cx.app, voice);
            self.say.type_in();
        }
        if cx.app.voices.pane == Shows::Teach && !kit_keys::steering() {
            self.teach.keys(ui, cx.app, voice, &mut self.ears);
        }
        if !lines {
            return;
        }
        let front = draft(cx.app, voice).and_then(|d| d.front().map(|t| (d.id, t.n, t.state == RowState::Done, d.takes.len())));
        // A press on the keyboard's own place goes to what has the ring.
        if !kit_keys::steering() {
            if pressed(ui, Key::Space) {
                match (self.lines.front(cx.app), front) {
                    (Some(pick), _) => self.ears.press(cx.app, voice, Sound::Line(pick)),
                    (None, Some((id, n, true, _))) => self.ears.press(cx.app, voice, Sound::Take(id, n)),
                    _ => cx.app.info("There is no take to play yet"),
                }
            }
            if pressed(ui, Key::Enter) || pressed(ui, Key::KeypadEnter) {
                match (self.lines.front(cx.app), front) {
                    (Some(pick), _) => self.lines.open(cx.app, voice, &pick, &mut self.ears),
                    (None, Some((id, n, true, _))) => keep(cx, id, n),
                    _ => cx.app.info("There is no take to keep yet"),
                }
            }
            for (key, back) in [(Key::LeftArrow, true), (Key::RightArrow, false)] {
                if ui.is_key_pressed(key)
                    && let Some((id, n, _, of)) = front
                    && let Some(d) = cx.app.voices.new_lines.draft_mut(id)
                {
                    d.picked = Some(if back { n.saturating_sub(1).max(1) } else { (n + 1).min(of) });
                    self.lines.leave(cx.app);
                }
            }
            for (key, by) in [(Key::UpArrow, -1), (Key::DownArrow, 1)] {
                if ui.is_key_pressed(key) {
                    self.lines.step(cx.app, by);
                }
            }
        }
        if let Some((id, n, done, _)) = front {
            if pressed(ui, Key::A) {
                let again = cx.app.new_line_retake(id, n);
                tell(cx.app, again);
            }
            if pressed(ui, Key::C) && done {
                self.ears.press(cx.app, voice, Sound::Beside(id, n));
            }
        }
        if pressed(ui, Key::Delete) || pressed(ui, Key::Backspace) {
            self.lines.ask_removal(cx.app);
        }
    }

    /// What the status line says of `voice`.
    fn words(&mut self, app: &mut App, voice: &str) -> Status {
        let cell = |id: &'static str, words: String, does: &'static str, acts: bool| Cell { id, words, does, acts };
        if app.voices.pane == Shows::Teach
            && let Some(b) = app.voice_board(voice)
        {
            let (hint, cells) = teach::status(&b);
            return Status { hint: hint.to_owned(), cells: cells.into_iter().map(|(id, words, does)| cell(id, words, does, false)).collect() };
        }
        let mut cells = Vec::new();
        let left = app.takes_left();
        if left > 0 {
            let words = if left == 1 { "1 take to say".to_owned() } else { format!("{left} takes to say") };
            cells.push(cell("takes", words, "Takes that wait or are being said. Escape stops them", false));
        }
        let running = app.voice_setup(voice).and_then(|s| s.running().cloned());
        if let Some(card) = &running {
            cells.push(cell("step", card.title.clone(), "The step that runs. Shows it", true));
            cells.extend(card.count.clone().map(|c| cell("count", c, "How far it is", false)));
            cells.extend(card.left.clone().map(|l| cell("left", l, "By how long it took so far", false)));
        } else {
            let rows = app.voice_real_lines(voice);
            let (all, with) = (rows.len(), rows.iter().filter(|l| l.words.is_some()).count());
            if app.voice_level().map().is_some() {
                let s = if all == 1 { "" } else { "s" };
                cells.push(cell("lines", format!("{all} line{s} on this level, {with} with words"), "The voice's own lines on the level that is open", false));
            }
            let (words, does) = match engine_of(voice) {
                Engine::Clone => (host_shell::words::fixed("Everything stays on this Mac"), "What it learns from, what it learnt and what it says are kept here and never sent anywhere"),
                Engine::Fish => ("Fish Audio says these", "The words typed here are sent to Fish Audio, with your own key"),
            };
            cells.push(cell("where", words.to_owned(), does, false));
        }
        let hint = match app.voices.pane {
            Shows::Lines if draft(app, voice).is_some_and(|d| d.front().is_some()) => "Space plays a take, Return keeps it.",
            Shows::Lines => "Type a line, then Command Return says it.",
            Shows::Setup if running.is_some() => return Status { hint: running.map(|c| c.title).unwrap_or_default(), cells: cells.into_iter().filter(|c| c.id != "step").collect() },
            Shows::Setup => "The steps go from the top. Stop, over them, ends the one that runs.",
            Shows::Teach => "",
        };
        Status { hint: hint.to_owned(), cells }
    }

    fn asked(&mut self, cx: &mut Cx<'_, '_>, voice: &str) {
        if std::mem::take(&mut cx.studio.more_asked.find) {
            interact::find(interact::Panel::Page);
        }
        if cx.app.frame.library.focus {
            cx.show_pane("library");
        }
        if self.shown != voice {
            self.shown = voice.to_owned();
            self.side.reset();
            self.lines = lines::Lines::default();
            self.teach = teach::Teach::default();
        }
    }

    /// The lines: the new one, then what the voice said and says.
    fn page(&mut self, cx: &mut Cx<'_, '_>, voice: &str) {
        use crate::ui::kit::layout::{Area, Pad};
        let ui = cx.ui;
        Area::here(ui, cx.room).scroll(ui, "##voice-page", |column| {
            column.inset(Pad::sides(MARGIN, space::EDGE), |entry| {
                entry.put(|w| self.say.draw(cx, voice, w, &mut self.ears, &mut self.lines));
            });
            column.put(|w| self.lines.draw(cx, voice, w, &mut self.ears));
        });
    }

    fn left(&mut self, cx: &mut Cx<'_, '_>, voice: &str) {
        let ui = cx.ui;
        let on = PANES.iter().position(|p| *p == cx.app.voices.pane).unwrap_or(0);
        if let Some(pane) = tabs::switch(ui, "voice-shows", &SHOWS, on).and_then(|n| PANES.get(n)) {
            cx.app.voices.pane = *pane;
        }
        if on == 1 {
            return;
        }
        bar::gap(ui);
        if on == 2 {
            self.play(cx, voice);
            return;
        }
        let new = Button::new("voice-new", "New line", "Starts another line. The one that is open waits in the list").icon(Icon::Add).key(Bound::Panel("Start another line"));
        if bar::centred(ui, size::BUTTON, || new.show(ui)) {
            another(cx.app, voice);
            self.say.type_in();
        }
        bar::next(ui);
        let off = (!cx.studio.dialogs).then_some("There is no file dialog here: voice.newline.batch takes the lines");
        let file = Button::new("voice-from-file", "Lines from a file", "Starts a line for each one in a text file, or in a table of text and name").icon(Icon::Upload).off(off);
        if bar::centred(ui, size::BUTTON, || file.show(ui)) {
            from_file(cx.app, voice);
        }
        bar::next(ui);
        let off = no_say(cx.app, voice);
        let all = Button::new("voice-say-all", "Say them all", "Makes takes of every line that has not been said").icon(Icon::Mouth).off(off.as_deref());
        if bar::centred(ui, size::BUTTON, || all.show(ui)) {
            let done = cx.app.new_line_say_all(voice);
            if tell(cx.app, done) == Some(0) {
                cx.app.info("No line waits to be said");
            }
        }
        bar::gap(ui);
        self.play(cx, voice);
    }

    fn play(&mut self, cx: &mut Cx<'_, '_>, voice: &str) {
        let ui = cx.ui;
        let row = self.lines.front(cx.app).map(Sound::Line);
        let take = draft(cx.app, voice).and_then(|d| d.front().filter(|t| t.said.is_some()).map(|t| Sound::Take(d.id, t.n)));
        let teach = cx.app.voices.pane == Shows::Teach;
        let what = if teach { self.teach.front(cx.app, voice) } else { row.or(take) };
        let off = what.is_none().then_some(if teach { "Pick a line first" } else { "Pick a line, or make a take first" });
        if Tool::new("voice-play", Icon::Play, "Play", "Plays the take or the line that is picked").key(Bound::Panel("Play what is picked, or stop")).off(off).show(ui)
            && let Some(what) = what
            && !self.ears.on(&what)
        {
            self.ears.press(cx.app, voice, what);
        }
        bar::next(ui);
        let busy = cx.app.takes_left() > 0 || cx.app.sound_state().playing;
        let off = (!busy).then_some("Nothing plays, and nothing is being said");
        if Tool::new("voice-stop", Icon::Stop, "Stop", "Stops the takes that are being said, else what plays").key(Bound::Panel("Stop the takes, or what plays")).off(off).show(ui) {
            stop(cx.app);
        }
    }

    fn right(&mut self, cx: &mut Cx<'_, '_>, voice: &str) {
        let ui = cx.ui;
        if cx.app.voices.pane == Shows::Setup {
            let off = cx.app.voice_setup(voice).is_none_or(|s| s.running().is_none()).then_some("No step of this voice runs");
            let stop = Button::new("voice-stop-step", "Stop", "Ends the step that runs. What it did so far stays").icon(Icon::Stop).width(STOP_W).off(off);
            if bar::centred(ui, size::BUTTON, || stop.show(ui)) {
                cx.app.voice_stop_job();
            }
            return;
        }
        let of = crate::app::voice_cast::pronouns(voice);
        let hint = format!("Search {} lines", of.their);
        let tip = Tip::new("Search the lines", "Shows the lines with these words, or this name").key(Bound::Shell(crate::app::shortcuts::Command::Find));
        interact::find_here(ui, interact::Panel::Page);
        let mut find = cx.app.voices.view.find.clone();
        if bar::centred(ui, size::SEARCH, || field::search(ui, "voice-find", tip, &hint, &mut find, FIND_W)) {
            cx.app.voices.view.find = find;
        }
        bar::next(ui);
        if cx.app.voices.pane == Shows::Teach {
            let now = self.teach.listed;
            if Tool::new("voice-filter", Icon::Filter, "Which lines", "Only the ones it learns from, or those that are left out").switch(now != Default::default()).show(ui) {
                menu::open_below(ui, FILTER, false);
            }
            if let Some(_list) = menu::popup(ui, FILTER) {
                for (n, (listed, words)) in teach::Listed::ALL.into_iter().enumerate() {
                    if MenuRow::new(&format!("voice-listed-{n}"), words).radio(listed == now).show(ui) {
                        self.teach.listed = listed;
                        ui.close_current_popup();
                    }
                }
            }
            return;
        }
        let shown = cx.app.voices.view.shown;
        let narrowed = shown != Default::default();
        if Tool::new("voice-filter", Icon::Filter, "Which lines", "Only the real ones, the made ones, or those with no words").switch(narrowed).show(ui) {
            menu::open_below(ui, FILTER, false);
        }
        if let Some(_list) = menu::popup(ui, FILTER) {
            for s in crate::app::voice_lines::Shown::ALL {
                if MenuRow::new(&format!("voice-shown-{}", s.id()), s.words()).radio(s == shown).show(ui) {
                    cx.app.voices.view.shown = s;
                    ui.close_current_popup();
                }
            }
        }
    }
}

/// Why `voice` says nothing new; `None` when it does.
fn no_say(app: &mut App, voice: &str) -> Option<String> {
    let facts = app.voice_facts(voice)?;
    match &facts.standing.say {
        Err(why) => Some(why.clone()),
        Ok(()) if !facts.status.built => Some("Find its lines first, in Set up".to_owned()),
        Ok(()) => None,
    }
}

fn from_file(app: &mut App, voice: &str) {
    let Some(file) = crate::ui::file_dialog::FileDialog::new().set_title("Choose the lines").add_filter("Lines", &["txt", "csv"]).pick_file() else {
        return;
    };
    let read = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()));
    if let Some(text) = said(app, read) {
        let made = app.new_lines_from(voice, &text);
        if let Some(ids) = tell(app, made) {
            let s = if ids.len() == 1 { "" } else { "s" };
            app.info(format!("{} new line{s}. Say them all makes their takes", ids.len()));
        }
    }
}

impl Screen for Voice {
    fn id(&self) -> &'static str {
        "voice"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Doc(Doc::Voice)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        interact::panel(ui, interact::Panel::Page);
        self.ears.follow(cx.app);
        let Some(voice) = cx.app.voices.doc.clone().filter(|v| cx.app.voice_name(v).is_some()) else {
            feedback::empty(ui, "voice-none", Icon::Mic, "Pick a voice", "The voices are at the left", None, cx.room);
            return;
        };
        self.asked(cx, &voice);
        self.keys(cx, &voice);
        // A take or a step moves on with the window's frames.
        if cx.app.takes_left() > 0 {
            crate::perf::keep_drawing("voice");
        }
        match cx.app.voices.pane {
            Shows::Lines => self.page(cx, &voice),
            Shows::Setup => self.setup.draw(cx, &voice),
            Shows::Teach => self.teach.draw(cx, &voice, &mut self.ears),
        }
        self.lines.removal(cx, &voice);
        self.side.removal(cx, &voice);
        self.status = self.words(cx.app, &voice);
        crate::ui::kit::touch::settle_cursor(ui);
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![
            Pane::new(VOICES, "Voices", Icon::Mic, Place::Left).size(size::LEFT.0),
            Pane::new(PROPERTIES, "Properties", Icon::Settings, Place::Right).size(size::RIGHT.0),
        ]
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        (place == Place::Left).then_some(VOICES)
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == VOICES {
            self.voices.draw(cx, &mut self.ears);
        } else {
            self.side.draw(cx, &mut self.lines, &mut self.ears);
        }
    }

    fn bars(&self, app: &App) -> Bars {
        Bars { tools: app.voices.doc.is_some(), strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(voice) = cx.app.voices.doc.clone() else { return };
        let right = if cx.app.voices.pane == Shows::Setup { STOP_W } else { FIND_W + bar::NEXT + size::TOOL };
        let (ui, w) = (cx.ui, cx.room[0]);
        bar::ends(ui, w, right, |end| match end {
            bar::End::Left => self.left(cx, &voice),
            bar::End::Right => self.right(cx, &voice),
        });
    }

    fn status(&self, _app: &App) -> Status {
        self.status.clone()
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "step" {
            cx.app.voices.pane = Shows::Setup;
        }
    }
}

#[cfg(test)]
mod tests;
