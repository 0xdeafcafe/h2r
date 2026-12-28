//! Game > Inspect > Session, Rendering and Objects
//! (docs/apps/studio/design/running-game.md): the running game as it says
//! it is, never the open scenario. One screen and one tab. The page says
//! what is in front: the objects alive in it ([`objects`]), the passes of
//! its picture ([`passes`]), or its session beside them ([`side`]).
//!
//! What it shows is the app's (`play::engine::live`), which `engine.live`
//! reads and sets too. A part is read once a second while it is drawn.

mod objects;
mod passes;
mod side;
#[cfg(test)]
mod tests;

pub(in crate::ui) use passes::Passes;

use std::time::{Duration, Instant};

use dear_imgui_rs::{Key, Ui};

use super::model::free;
use crate::app::panel_state::{Fix, Panel, State as Standing};
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App};
use crate::play::engine::live::{EVERY, PAGE, State, Which};
use crate::plain;
use crate::ui::interact;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{search, seeking};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, live, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const SESSION: &str = "session";
const PROPERTIES: &str = "properties";
const MEMORY: &str = "memory";
const TIMING: &str = "timing";
const EDITS: &str = "game-edits";
const PASSES: &str = "passes";
const FIND: &str = "Find objects";
/// How long a game may take to answer before the page says it does not.
const PATIENCE: Duration = Duration::from_secs(3);
/// After this long with not one word of a game it is no longer said to
/// load.
const HUNG: Duration = Duration::from_secs(60);

const VIEWS: [(&str, &str); 2] = [
    ("Objects", "What is alive in the game, and what it holds of one of them (1)"),
    ("Rendering", "The passes of the game's picture, each to leave out or draw alone (2)"),
];

const HOLD: &str = "Stops reading the game once a second and keeps what is shown. An object, a search or a page asked for is still read once";
const GO: &str = "Shows it in the World, where the game has it";
const TAG: &str = "Opens the tag it was made from";
const OFF: &str = "Leaves the pass out of the game's picture. Press again to draw it";
const SOLO: &str = "Draws the pass alone. Press again to draw them all";
const RESET: &str = "Draws every pass again";

/// A key of the screen and what it does. Its tools and its tooltips name
/// the same ones.
const KEYS: [(Key, Does); 15] = [
    (Key::Key1, Does::View(LinkPage::Objects)),
    (Key::Key2, Does::View(LinkPage::Rendering)),
    (Key::Key3, Does::View(LinkPage::Session)),
    (Key::H, Does::Hold),
    (Key::F, Does::Find),
    (Key::Comma, Does::Turn { back: true }),
    (Key::Period, Does::Turn { back: false }),
    (Key::J, Does::Go { tag: false }),
    (Key::T, Does::Go { tag: true }),
    (Key::C, Does::Copy),
    (Key::O, Does::Set("off")),
    (Key::S, Does::Set("solo")),
    (Key::R, Does::Reset),
    (Key::Y, Does::Undo),
    (Key::Escape, Does::Leave),
];

/// Something the screen does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    View(LinkPage),
    Hold,
    Find,
    /// Another page of the objects.
    Turn {
        back: bool,
    },
    /// To the object that is picked, or its tag.
    Go {
        tag: bool,
    },
    /// The name of what is picked.
    Copy,
    /// The pass that is picked: `off` or `solo`, and off again.
    Set(&'static str),
    Reset,
    Undo,
    Leave,
    /// Another game, in place of one that has stopped answering.
    Choose,
}

/// Why there is nothing to show, and the one way on.
#[derive(Clone, Debug, PartialEq)]
struct Instead {
    icon: Icon,
    words: String,
    hint: String,
    act: Option<Fix>,
}

impl Instead {
    fn new(icon: Icon, words: impl Into<String>, hint: impl Into<String>, act: Option<Fix>) -> Self {
        Self { icon, words: words.into(), hint: hint.into(), act }
    }
}

/// What gets a game: one on the open level, else one that runs already.
fn way(app: &App) -> Fix {
    if app.session.is_open() { Fix::StartGame } else { Fix::PairGame }
}

/// What to say in place of `which`'s part of the game, while there is none
/// of it.
fn instead(app: &App, which: Which, now: Instant) -> Option<Instead> {
    let live = &app.pairing.engine_live;
    if live.session_key().is_none() {
        if let Some(need) = crate::play::need::waiting(app) {
            return Some(Instead::new(Icon::Clock, need.reason(), "This page fills as soon as it answers", None));
        }
        return Some(match app.panel_state(Panel::Game) {
            Standing::Loading(l) => Instead::new(Icon::Clock, l.step, "This page fills as soon as it answers", None),
            Standing::Error(f) => Instead::new(Icon::Warning, f.what, f.why, Some(way(app))),
            Standing::Ready => {
                Instead::new(Icon::Clock, "The game has just been found", "Its first answer is on its way", None)
            }
            _ if app.session.is_open() => Instead::new(
                Icon::Controller,
                "Inspect this level in play",
                "Start the game to see live objects, memory use and rendering.",
                Some(Fix::StartGame),
            ),
            _ => Instead::new(
                Icon::Controller,
                "Inspect a running game",
                "Connect to a game on this Mac or another device, or open a level and press Play.",
                Some(Fix::PairGame),
            ),
        });
    }
    if live.state(which) != State::Ready
        && let Some(words) = hung(app, which, now)
    {
        return Some(Instead::new(Icon::Warning, words, STOPPED, Some(Fix::PairGame)));
    }
    match live.state(which) {
        State::Offline | State::Ready => None,
        State::Failed => {
            let gate = live.gate(which);
            let why = match (gate.refused.first(), gate.absent.is_empty()) {
                (Some(why), _) => plain::told(why),
                (None, false) => lacking(&gate.absent),
                (None, true) => gate.failed.as_deref().map(plain::told).unwrap_or_default(),
            };
            Some(Instead::new(
                Icon::Warning,
                "The game does not answer",
                format!("{why}. It is asked again every second"),
                Some(Fix::PairGame),
            ))
        }
        State::Waiting => Some(match live.waited(which, now).filter(|t| *t >= PATIENCE) {
            Some(t) if live.gate(which).loading => {
                let hint = format!("This page fills once the level is in. It was asked {} s ago", t.as_secs());
                Instead::new(Icon::Clock, LOADING, hint, Some(Fix::PairGame))
            }
            Some(t) => {
                let words = format!("The game has not answered for {} s", t.as_secs());
                Instead::new(Icon::Warning, words, "It may be loading a level, or have stopped", Some(Fix::PairGame))
            }
            None => Instead::new(Icon::Clock, "Waiting for the game to answer", "It was asked a moment ago", None),
        }),
    }
}

/// Says it over the whole of `room`, or in a pane, which leaves the way on
/// to the document. The way on when it was pressed.
fn say(ui: &Ui, id: &str, it: &Instead, buttons: bool, room: [f32; 2]) -> Option<Fix> {
    let act = it.act.filter(|_| buttons).map(|fix| match fix {
        Fix::StartGame => ("Start the game", "Starts a game on the open level, with your edits in it"),
        _ => CHOOSE,
    });
    let hint = if buttons { it.hint.as_str() } else { "" };
    feedback::empty(ui, id, it.icon, &it.words, hint, act, room).then_some(it.act).flatten()
}

/// How old a read is, once it is older than the ones that follow it.
fn old(at: Instant, now: Instant) -> Option<String> {
    let age = now.saturating_duration_since(at);
    (age > EVERY * 3).then(|| format!("Read {} s ago", age.as_secs()))
}

const LOADING: &str = "The game is loading";
const STOPPED: &str = "It has most likely stopped. Restart in the bar starts it again, or choose another game";
const CHOOSE: (&str, &str) = ("Choose a game", "Lists the games running on this Mac, and pairs one on another");

/// That the game has said nothing at all for so long that it is not taken
/// to be loading any more.
fn hung(app: &App, which: Which, now: Instant) -> Option<String> {
    let silent = app.pairing.engine_live.silent(which, now).filter(|t| *t >= HUNG)?;
    Some(format!("The game has not answered for {} s", silent.as_secs()))
}

/// That the game is too busy with a level to answer, and how long ago it
/// last said all that `which` shows.
fn loading(app: &App, which: Which, now: Instant) -> Option<String> {
    let gate = app.pairing.engine_live.gate(which);
    gate.loading.then(|| match gate.whole {
        Some(at) => format!("{LOADING}: read {} s ago", now.saturating_duration_since(at).as_secs()),
        None => LOADING.to_owned(),
    })
}

/// What a call of the game's would have said.
fn asked_for(method: &str) -> &'static str {
    match method {
        "session.status" => "what it is doing",
        "session.takeover_info" => "which process it is",
        "game.code" => "how its code was built",
        "load.progress" => "how far a load has come",
        "host.memory" => "how much memory it holds",
        "host.memory.gpu" => "what it holds on the GPU",
        "world.pools" => "how full its arrays are",
        "world.query" => "what is alive in it",
        "world.object" => "what an object holds",
        _ => "all that this page shows",
    }
}

/// What the game does not tell, of the calls it does not offer.
fn lacking(absent: &[&'static str]) -> String {
    plain::keep(&format!("the game does not offer {}", absent.join(", ")));
    format!("This game does not say {}", absent.iter().map(|m| asked_for(m)).collect::<Vec<_>>().join(", or "))
}

/// What the last read of `which` did not give, over what it did. A load is
/// said once, and is nothing wrong.
fn lacks(app: &App, which: Which, now: Instant) -> Vec<(Level, String)> {
    // It is all there is to say of a game that has stopped.
    if let Some(words) = hung(app, which, now) {
        return vec![(Level::Warning, words)];
    }
    let gate = app.pairing.engine_live.gate(which);
    let mut out: Vec<_> = loading(app, which, now).map(|words| (Level::Info, words)).into_iter().collect();
    out.extend(gate.refused.iter().map(|why| (Level::Warning, plain::told(why))));
    if !gate.absent.is_empty() {
        out.push((Level::Info, lacking(&gate.absent)));
    }
    out
}

/// What is said over the page of `which`, in its own place, with another
/// game to choose once this one has stopped. The room under it.
fn over(app: &App, which: Which, ui: &Ui, said: &[(Level, String)], area: Area) -> (Area, Option<Does>) {
    let act = hung(app, which, Instant::now()).map(|_| CHOOSE);
    let mut dock = Dock::new(ui, area);
    let chosen = dock.top(live::NOTE, |_| live::note_with(ui, "running-said", said, act));
    (dock.rest(), chosen.filter(|&pressed| pressed).map(|_| Does::Choose))
}

#[derive(Default)]
pub(in crate::ui) struct Running {
    objects: objects::Objects,
    passes: passes::Passes,
    side: side::Side,
    /// The page it last drew: one that comes brings its pane.
    page: Option<Page>,
    /// The search is to have the keyboard.
    find: bool,
}

fn rendering(page: Page) -> bool {
    page == Page::Link(LinkPage::Rendering)
}

impl Running {
    fn keys(&mut self, cx: &mut Cx<'_, '_>, document: bool, compact: bool) {
        let ui = cx.ui;
        let io = ui.io();
        if !cx.focused || !free(ui) || io.key_ctrl() || io.key_super() || io.key_alt() {
            return;
        }
        for (key, does) in KEYS {
            if ui.is_key_pressed_with_repeat(key, false) {
                if compact {
                    match does {
                        Does::Set(mode) => self.passes.turn(cx, mode),
                        Does::Reset => self.passes.reset(cx),
                        Does::Undo => self.passes.undo(cx),
                        Does::Copy => self.passes.copy(cx),
                        Does::Leave => self.passes.picked = None,
                        _ => self.run(cx, does),
                    }
                } else {
                    self.run(cx, does);
                }
            }
        }
        let by = isize::from(ui.is_key_pressed(Key::DownArrow)) - isize::from(ui.is_key_pressed(Key::UpArrow));
        if document && by != 0 {
            if rendering(cx.page) { self.passes.step(by) } else { self.objects.step(cx.app, by) }
        }
    }

    fn run(&mut self, cx: &mut Cx<'_, '_>, does: Does) {
        let passes = rendering(cx.page);
        match does {
            Does::Choose => cx.studio.run_fix(cx.ui, cx.app, Fix::PairGame, cx.actions),
            Does::View(page) => {
                if cx.page != Page::Link(page) {
                    cx.actions.push(Action::Go(crate::app::shell::Dest::Key(page.key().into())));
                }
                if page == LinkPage::Session {
                    cx.show_pane(SESSION);
                }
            }
            Does::Hold => {
                let live = &mut cx.app.pairing.engine_live;
                live.hold = !live.hold;
            }
            Does::Set(mode) if passes => self.passes.turn(cx, mode),
            Does::Reset if passes => self.passes.reset(cx),
            Does::Undo => self.passes.undo(cx),
            Does::Copy if passes => self.passes.copy(cx),
            Does::Leave if passes => self.passes.picked = None,
            Does::Set(_) | Does::Reset => {}
            _ if passes => {}
            Does::Find => self.find = true,
            Does::Turn { back } => objects::turn(cx.app, back),
            Does::Go { tag } => objects::go(cx.app, tag),
            Does::Copy => objects::copy(cx),
            Does::Leave => cx.app.pairing.engine_live.select(None),
        }
    }

    fn object_tools(&mut self, cx: &mut Cx<'_, '_>) -> Option<Does> {
        let ui = cx.ui;
        let mut asked = None;
        let live = &cx.app.pairing.engine_live;
        let (back, on) = objects::ends(live);
        let words = format!("Shows the {PAGE} objects before these");
        if Tool::new("running-before", Icon::Back, "The objects before", &words)
            .key(Bound::Own(","))
            .off((!back).then_some("These are the first"))
            .show(ui)
        {
            asked = Some(Does::Turn { back: true });
        }
        bar::next(ui);
        let words = format!("Shows the {PAGE} objects after these");
        if Tool::new("running-after", Icon::Forward, "The objects after", &words)
            .key(Bound::Own("."))
            .off((!on).then_some("These are the last"))
            .show(ui)
        {
            asked = Some(Does::Turn { back: false });
        }
        asked
    }

    fn pass_tools(&mut self, cx: &mut Cx<'_, '_>) -> Option<Does> {
        let ui = cx.ui;
        let mut asked = None;
        let row = self.passes.row();
        let off = row.map_or(Some("Pick a pass first"), passes::fixed);
        let is = |mode: &str| row.is_some_and(|r| r.requested == mode);
        if Tool::new("running-off", Icon::Remove, "Leave it out", OFF)
            .key(Bound::Own("O"))
            .switch(is("off"))
            .off(off)
            .show(ui)
        {
            asked = Some(Does::Set("off"));
        }
        bar::next(ui);
        if Tool::new("running-solo", Icon::Show, "Draw it alone", SOLO)
            .key(Bound::Own("S"))
            .switch(is("solo"))
            .off(off)
            .show(ui)
        {
            asked = Some(Does::Set("solo"));
        }
        bar::gap(ui);
        let none = (self.passes.turned() == 0).then_some("Every pass is drawn");
        if Tool::new("running-reset", Icon::Undo, "Draw them all", RESET).key(Bound::Own("R")).off(none).show(ui) {
            asked = Some(Does::Reset);
        }
        bar::next(ui);
        if Tool::new("running-undo", Icon::Undo, "Undo", "Restore the previous pass settings")
            .key(Bound::Own("Y"))
            .off((!self.passes.can_undo()).then_some("No pass change to undo"))
            .show(ui)
        {
            asked = Some(Does::Undo);
        }
        asked
    }
}

impl Screen for Running {
    fn id(&self) -> &'static str {
        "running"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        matches!(page, Page::Link(link) if link.of_the_game())
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let memory = Pane::new(MEMORY, "Memory", Icon::Layers, Place::Foot).size(size::RUNNING_MEMORY);
        let timing = Pane::new(TIMING, "Timing", Icon::Clock, Place::Foot).size(size::RUNNING_MEMORY);
        let below = if rendering(app.front_page()) { [timing, memory] } else { [memory, timing] };
        let mut panes = vec![
            Pane::new(SESSION, "Session", Icon::Info, Place::Left).key(Bound::Own("3")),
            Pane::new(PROPERTIES, "Properties", Icon::Settings, Place::Right).size(size::GAME_INSPECTOR),
        ];
        if !rendering(app.front_page()) {
            panes.push(Pane::new(PASSES, "Passes", Icon::Layers, Place::Below).size(size::LEFT.1[1]));
        }
        panes.extend(below);
        panes.push(Pane::new(EDITS, "Edits for the game", Icon::Undo, Place::Below).size(size::LEFT.1[1]));
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some(SESSION),
            Place::Right => Some(PROPERTIES),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == EDITS {
            cx.studio.play.waiting(cx.ui, cx.app, cx.room, cx.focused);
            return;
        }
        self.keys(cx, false, id == PASSES);
        let asked = match id {
            SESSION => self.side.session(cx),
            MEMORY => self.side.memory(cx),
            PASSES => {
                self.passes.compact(cx);
                None
            }
            TIMING => passes::timing(cx),
            _ if rendering(cx.page) => self.passes.properties(cx),
            _ => self.side.object(cx),
        };
        if let Some(does) = asked {
            self.run(cx, does);
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        if id != EDITS {
            return None;
        }
        let count = app.pairing.pending.sorted().count();
        (count > 0).then(|| count.to_string())
    }

    fn pane_title(&self, _app: &App, id: &str) -> Option<String> {
        (id == PASSES).then(|| "Rendering".into())
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let passes = rendering(cx.page);
        let mut asked = None;
        let find_width = size::SCENE_SEARCH;
        bar::tools(ui, "running-more", cx.room[0], if passes { 0.0 } else { find_width }, |end, _| match end {
            bar::End::Left => {
                if let Some(n) = tabs::switch(ui, "running-view", &VIEWS, usize::from(passes)) {
                    asked = Some(Does::View([LinkPage::Objects, LinkPage::Rendering][n]));
                }
                bar::gap(ui);
                let hold = cx.app.pairing.engine_live.hold;
                let icon = if hold { Icon::Play } else { Icon::Pause };
                let off = passes.then_some("Only the objects are read again each second. Press Objects to hold them");
                if Tool::new("running-hold", icon, "Hold", HOLD).key(Bound::Own("H")).switch(hold).off(off).show(ui) {
                    asked = Some(Does::Hold);
                }
                bar::next(ui);
                let hit = if passes { self.pass_tools(cx) } else { self.object_tools(cx) };
                asked = hit.or(asked.take());
                if !passes && let Some(count) = objects::shown(&cx.app.pairing.engine_live) {
                    bar::gap(ui);
                    bar::said(ui, &count);
                }
            }
            bar::End::Right if passes => {}
            bar::End::Right => bar::centred(ui, size::SEARCH, || {
                let live = &mut cx.app.pairing.engine_live;
                let mut words = live.filter.clone();
                let tip = Tip::new(
                    FIND,
                    "By kind (weapon, vehicle) or by letters of the tag's name. The game looks through them all",
                )
                .key(Bound::Own("F"));
                let mut changed = false;
                let mut draw = || changed = search(ui, "running-find", tip, FIND, &mut words, find_width);
                if std::mem::take(&mut self.find) {
                    seeking(draw);
                } else {
                    draw();
                }
                if changed {
                    live.set_filter(&words);
                }
            }),
        });
        if let Some(does) = asked {
            self.run(cx, does);
        }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        interact::panel(ui, interact::Panel::Page);
        if self.page != Some(cx.page) {
            self.page = Some(cx.page);
            if cx.page == Page::Link(LinkPage::Session) {
                cx.show_pane(SESSION);
            }
        }
        let passes = rendering(cx.page);
        let which = if passes { Which::Rendering } else { Which::Objects };
        cx.app.pairing.engine_live.want(which);
        cx.app.pairing.reads_game(Instant::now());
        self.keys(cx, true, false);
        // The passes come by the link, which has its own say.
        let it = instead(cx.app, which, Instant::now())
            .filter(|_| !passes || cx.app.pairing.engine_live.session_key().is_none());
        if let Some(it) = it {
            if passes {
                self.passes.forget();
            }
            if let Some(fix) = say(ui, "running-none", &it, true, cx.room) {
                cx.studio.run_fix(ui, cx.app, fix, cx.actions);
            }
            return;
        }
        let area = Area::here(ui, cx.room);
        let asked = if passes {
            self.passes.draw(cx, area)
        } else {
            let (remaining, command) = self.side.preview(cx, area);
            let row = self.objects.draw(cx, remaining);
            command.or(row)
        };
        if let Some(does) = asked {
            self.run(cx, does);
        }
    }

    fn status(&self, app: &App) -> Status {
        let live = &app.pairing.engine_live;
        if live.session_key().is_none() {
            return Status {
                hint: "The running game supplies these readings. Changes here leave your level file untouched.".into(),
                cells: Vec::new(),
            };
        }
        let passes = rendering(app.front_page());
        let gate = live.gate(if passes { Which::Rendering } else { Which::Objects });
        let mut cells = Vec::new();
        if passes && self.passes.turned() > 0 {
            let words = format!(
                "{} not as the game draws it",
                crate::app::frame::plural(self.passes.turned(), "pass", "passes")
            );
            cells.push(Cell {
                id: "turned",
                words,
                does: "Passes left out or drawn alone. Press to draw them all",
                acts: true,
            });
        }
        // H holds the passes as much as the objects, so both say so.
        if live.hold {
            cells.push(Cell {
                id: "held",
                words: "Held".into(),
                does: "The game is not read once a second. Press to go on",
                acts: true,
            });
        } else if let Some(at) = gate.answered {
            let now = Instant::now();
            let which = if passes { Which::Rendering } else { Which::Objects };
            let words = match (hung(app, which, now), gate.loading) {
                (Some(_), _) => "No answer".into(),
                (None, true) => "Loading".into(),
                (None, false) => old(at, now).unwrap_or_else(|| "Live".into()),
            };
            cells.push(Cell {
                id: "age",
                words,
                does: "Whether the game still answers. It is read once a second",
                acts: false,
            });
        }
        if !passes {
            if let Some(table) = live.objects.table.as_ref().map(|read| &read.value) {
                let shown = table.rows.len();
                if table.truncated() || table.offset > 0 {
                    cells.push(Cell {
                        id: "objects",
                        words: format!("{shown} of {} objects", table.total),
                        does: "Objects on this page out of those that match the search",
                        acts: false,
                    });
                }
            }
            if let Some(rate) = live.session.as_ref().and_then(|session| session.fps) {
                cells.push(Cell { id: "rate", words: format!("{rate:.0} fps"), does: "Frames shown a second", acts: false });
            }
        }
        let hint = match (passes, live.query.selected.is_some(), self.passes.picked.is_some()) {
            (false, false, _) => {
                "Press an object to see what the game holds of it. F finds, comma and full stop turn the page."
            }
            (false, true, _) => "H holds the readings. Enter goes to the object in the World. T opens its tag.",
            (true, _, false) => "Press a pass to leave it out or draw it alone. R draws them all again.",
            (true, _, true) => "O leaves it out, S draws it alone, Esc lets it go.",
        };
        Status { hint: hint.into(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "held" => self.run(cx, Does::Hold),
            "turned" => self.passes.reset(cx),
            _ => {}
        }
    }
}
