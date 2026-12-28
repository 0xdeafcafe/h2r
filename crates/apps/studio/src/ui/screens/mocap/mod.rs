//! Acting a movement out for a character (docs/apps/studio/mocap.md): where
//! the camera and the character are chosen, the recording, what is cleaned
//! of a take and the clip it becomes. The two pictures are in [`pictures`],
//! the lists at the left in [`lists`] and [`clips`], what is said and set at the
//! right in [`side`] and [`put`], and what is over time in [`tracks`] and
//! [`joins`].
//!
//! What it shows and does is the app's (`app::mocap`), which `mocap.view`
//! and `mocap.do` work on too.

mod clips;
mod joins;
mod lists;
mod pictures;
mod put;
mod side;
mod tracks;

use std::collections::BTreeMap;
use std::rc::Rc;

use dear_imgui_rs::{Key, MouseButton, StyleVar, Ui};
use mocap::FPS;

use super::model::free;
use crate::app::mocap::{Act, Show, Step, WORDS};
use crate::app::shell::Page;
use crate::app::App;
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::two_up::Names;
use crate::ui::kit::{bar, form, tabs};
use crate::ui::pose::{self, Who, short_name};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const CAMERA: &str = "camera";
const WHO: &str = "who";
const YOU: &str = "you";
const TAKES: &str = "takes";
const RECORDING: &str = "recording";
const TIMELINE: &str = "timeline";
const CLEAN: &str = "clean";
const CLIPS: &str = "clips";
const PUT: &str = "put";
const JOINS: &str = "joins";

/// How tall the panes at the foot start.
const WHO_H: f32 = 232.0;
const RECORDING_H: f32 = 176.0;
const JOINS_H: f32 = 210.0;
/// How wide the choices in the bar are.
const SHOW_W: f32 = 132.0;
const HOLDING_W: f32 = 148.0;
const TIMELINE_H: f32 = 304.0;

const VIEWS: Names<'static> = Names([
    ("Side by side", "You and the character next to each other. Drag the line between them"),
    ("Overlaid", "The character standing where you are, as large as you. The slider goes from you to him"),
    ("You big", "You over the page, the character small in a corner. Click the small one to swap them"),
    ("Character big", "The character over the page, you small in a corner. Click the small one to swap them"),
]);

const WHOSE: [(&str, &str); 2] = [("Yours", "Yours, as it will be in the game"), ("The game's", "The one of his that yours takes the place of")];

const OUT: &str = "Stop the recording first";

/// Do `act`. What came of it is in the status bar.
fn act(app: &mut App, act: &Act) {
    let _said = app.mocap_act(act);
}

/// Why an edit did nothing.
fn told(app: &mut App, done: Result<bool, String>) {
    if let Err(why) = done {
        app.mocap.said = Some(Err(why));
    }
}

/// Put the playhead at `at` seconds of what is in front.
fn go(app: &mut App, at: f32) {
    app.mocap_go(at);
}

/// Play the take, or stop. At its end it starts again.
fn toggle(app: &mut App) {
    let long = app.mocap_long();
    if long <= 0.0 {
        return;
    }
    let ended = app.mocap_head() >= long - 0.5 / FPS as f32;
    let bench = &mut app.mocap;
    bench.playing = !bench.playing;
    if bench.playing && ended {
        let from = bench.range.filter(|_| bench.step != Step::PutIn).map_or(0.0, |r| r[0]);
        go(app, from);
    }
}

/// Start the camera on a take, or keep the one that runs.
fn record_or_stop(app: &mut App) {
    let what = if app.mocap.busy() { Act::Stop {} } else { Act::Record {} };
    act(app, &what);
}

/// The playhead on the next part the camera guessed, from the start again
/// after the last.
fn next_guess(app: &mut App) {
    let Some(solved) = app.mocap_solved() else { return };
    let now = f64::from(app.mocap.head) + 1e-3;
    let to = solved.guesses.iter().find(|g| g.from > now).or(solved.guesses.first()).map(|g| g.from as f32);
    match to {
        Some(at) => go(app, at),
        None => app.mocap.said = Some(Ok("The camera guessed nothing in this take".to_owned())),
    }
}

/// The first guess at the playhead is right.
fn looks_right(app: &mut App) {
    match app.mocap_guessed().first() {
        Some((guess, _)) => act(app, &Act::LooksRight { guess: *guess }),
        None => app.mocap.said = Some(Err("Nothing is guessed at the playhead. G goes to the next guess".to_owned())),
    }
}

/// Look at the one yours takes the place of, or at yours again.
fn other_one(app: &mut App) {
    let yours = app.mocap.put.his;
    act(app, &Act::Yours { yours });
}

/// Whether the keyboard is the page's: it is in front, and none of the panes
/// beside it with keys of their own has the focus.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    use interact::Panel;
    app.mocap_in_front() && !matches!(interact::focused(), Some(Panel::Outliner | Panel::TagData | Panel::Library))
}

/// The seconds a time bar shows: `4.2 s`.
fn secs(at: f32) -> String {
    format!("{at:.1} s")
}

fn pressed(ui: &Ui, key: Key) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

/// The section heads of a pane that a press opened or folded. All are open
/// at first.
#[derive(Default)]
struct Folds(BTreeMap<&'static str, bool>);

impl Folds {
    /// The head `id`, with `note` after its words. Whether what is under it
    /// is drawn.
    fn band(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str) -> bool {
        let open = self.0.entry(id).or_insert(true);
        form::band(ui, id, words, note, open);
        *open
    }
}

#[derive(Default)]
pub(in crate::ui) struct Mocap {
    who: Option<(usize, Rc<Who>)>,
    pictures: pictures::Pictures,
    lists: lists::Lists,
    clips: clips::Clips,
    joins: joins::Joins,
    side: side::Side,
    tracks: tracks::Tracks,
}

/// What he holds: nothing, or one of the weapons of this level.
fn holding(ui: &Ui, app: &mut App) {
    bar::word(ui, "Holding");
    let read = app.mocap_weapons();
    let off = match &read {
        None => Some("The weapons of this level are being read".to_owned()),
        Some(Err(why)) => Some(why.clone()),
        Some(Ok(_)) => None,
    };
    let all = read.and_then(Result::ok).unwrap_or_default();
    let now = app.mocap.joined().holding.clone();
    let on = now.as_ref().map_or(Some(0), |path| all.iter().position(|w| w.path == *path).map(|n| n + 1));
    let words: Vec<&str> = std::iter::once("As the clip").chain(all.iter().map(|w| w.name.as_str())).collect();
    let shown = on.map_or("Not in this level", |n| words[n]);
    let tip = Tip::new("Holding", "How he stands and where his hands stay go by it. As the clip: what the one it replaces is for");
    if let Some(n) = Combo::new("mocap-holding", tip, shown, HOLDING_W).bar().off(off.as_deref()).choose(ui, &words, on.unwrap_or(words.len())) {
        let holding = n.checked_sub(1).map(|n| all[n].path.clone());
        let set = serde_json::json!({ "holding": holding });
        act(app, &Act::Join { set: set.as_object().cloned().unwrap_or_default() });
    }
}

impl Mocap {
    /// Who is in front, asked once a frame before any part draws.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) -> Rc<Who> {
        let ui = cx.ui;
        let frame = ui.frame_count();
        if let Some((at, who)) = &self.who
            && *at == frame
        {
            return who.clone();
        }
        cx.app.mocap_ready();
        let studio = &mut *cx.studio;
        let who = Rc::new(studio.pose.who(cx.app, cx.gpu, &mut studio.map_list));
        self.who = Some((frame, who.clone()));
        // A drag that is let go of is one step, and is written once.
        if !ui.is_mouse_down(MouseButton::Left) && !ui.is_any_item_active() && (self.side.let_go() | self.tracks.let_go() | self.joins.let_go() | self.pictures.let_go()) {
            cx.app.mocap_settled();
        }
        who
    }

    /// The page's keys (`app::shortcuts`, "Motion capture"), in the part
    /// that has the keyboard. The timeline answers those of time itself.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, timeline: bool) {
        let ui = cx.ui;
        let io = ui.io();
        if !cx.focused || !free(ui) || ui.is_any_item_active() || io.key_alt() || io.key_super() || io.key_ctrl() || io.key_shift() {
            return;
        }
        let app = &mut *cx.app;
        let live = matches!(app.mocap.step, Step::SetUp | Step::Record);
        if matches!(app.mocap.step, Step::Record | Step::CleanUp) {
            app.mocap.two.keys(ui);
        }
        if app.mocap.step != Step::CleanUp {
            self.pictures.fixing = None;
        }
        // While a joint is put right, the arrows, N and Esc are its own.
        if self.pictures.fixing.is_some() && self.pictures.fix_keys(ui, app) {
            return;
        }
        if pressed(ui, Key::B) {
            app.mocap.bones = !app.mocap.bones;
        }
        if pressed(ui, Key::M) {
            app.mocap.mirror = !app.mocap.mirror;
        }
        if live {
            if pressed(ui, Key::Space) {
                record_or_stop(app);
            } else if pressed(ui, Key::Escape) && app.mocap.busy() {
                act(app, &Act::Discard {});
            }
            return;
        }
        if app.mocap.step == Step::CleanUp {
            if pressed(ui, Key::G) {
                next_guess(app);
            }
            if pressed(ui, Key::L) {
                looks_right(app);
            }
            if pressed(ui, Key::F) {
                self.pictures.fix_by_hand(app);
            }
            if pressed(ui, Key::T) {
                act(app, &Act::TrimToAction {});
            }
        } else if pressed(ui, Key::O) {
            other_one(app);
        }
        if timeline {
            return;
        }
        if pressed(ui, Key::Space) {
            toggle(app);
        }
        if !ui.is_any_item_focused() {
            if pressed(ui, Key::Home) {
                go(app, 0.0);
            }
            if pressed(ui, Key::End) {
                go(app, f32::MAX);
            }
        }
        for (key, by) in [(Key::Comma, -1.0), (Key::Period, 1.0)] {
            if ui.is_key_pressed(key) {
                let at = ((app.mocap_head() * FPS as f32).round() + by) / FPS as f32;
                go(app, at);
            }
        }
    }

    /// The four parts, and how the pictures stand.
    fn left(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let on = Step::ALL.iter().position(|s| *s == app.mocap.step).unwrap_or(0);
        if let Some(n) = tabs::switch(ui, "mocap-step", &Step::ALL.map(Step::words), on).filter(|n| *n != on) {
            act(app, &Act::Step { step: Step::ALL[n] });
        }
        if matches!(app.mocap.step, Step::Record | Step::CleanUp) {
            bar::gap(ui);
            app.mocap.two.buttons(ui, "mocap-view", VIEWS);
        }
        if app.mocap.step == Step::CleanUp {
            bar::gap(ui);
            bar::word(ui, "Show");
            let on = Show::ALL.iter().position(|s| *s == app.mocap.show).unwrap_or(0);
            let words = Show::ALL.map(|s| s.words().0);
            let tip = Tip::new("Show", Show::ALL[on].words().1);
            if let Some(n) = Combo::new("mocap-show", tip, words[on], SHOW_W).bar().choose(ui, &words, on) {
                act(app, &Act::Show { show: Show::ALL[n] });
            }
        }
        if app.mocap.step == Step::PutIn {
            bar::gap(ui);
            let on = usize::from(app.mocap.put.his);
            if let Some(n) = tabs::switch(ui, "mocap-whose-clip", &WHOSE, on).filter(|n| *n != on) {
                act(app, &Act::Yours { yours: n == 0 });
            }
        }
        bar::gap(ui);
        if Tool::new("mocap-bones", Icon::Bone, "Bones", "Shows the bones over you and over him").switch(app.mocap.bones).key(Bound::Panel("Show the bones")).show(ui) {
            app.mocap.bones = !app.mocap.bones;
        }
        bar::next(ui);
        let does = "Shows both as in a mirror: your left is at the left. The clip keeps left and right as they are";
        if Tool::new("mocap-mirror", Icon::Mirror, "Mirror", does).switch(app.mocap.mirror).key(Bound::Panel("Left is right, as in a mirror")).show(ui) {
            app.mocap.mirror = !app.mocap.mirror;
        }
        if app.mocap.step == Step::PutIn {
            bar::gap(ui);
            holding(ui, app);
        }
    }
}

impl Screen for Mocap {
    fn id(&self) -> &'static str {
        "mocap"
    }

    fn shows(&self, app: &App, _page: Page) -> bool {
        app.mocap_in_front()
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let takes = Pane::new(TAKES, "Takes", Icon::Film, Place::Left).size(size::LEFT.0);
        match app.mocap.step {
            Step::SetUp => vec![
                Pane::new(CAMERA, "Camera", Icon::Camera, Place::Left).size(size::LEFT.0),
                Pane::new(YOU, "You", Icon::Players, Place::Right).size(size::RIGHT.0),
                Pane::new(WHO, "Who you become", Icon::Players, Place::Foot).size(WHO_H),
            ],
            Step::Record => vec![
                takes,
                Pane::new(RECORDING, "Recording", Icon::Record, Place::Foot).size(RECORDING_H),
            ],
            Step::CleanUp => vec![
                takes,
                Pane::new(CLEAN, "Clean up", Icon::Smooth, Place::Right).size(size::RIGHT.0),
                Pane::new(TIMELINE, "Timeline", Icon::Film, Place::Foot).size(TIMELINE_H),
            ],
            Step::PutIn => vec![
                Pane::new(CLIPS, "Clips", Icon::List, Place::Left).size(size::LEFT.0),
                Pane::new(PUT, "Put it in the game", Icon::Package, Place::Right).size(size::RIGHT.0),
                Pane::new(JOINS, "How it joins up", Icon::Film, Place::Foot).size(JOINS_H),
            ],
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let count = app.mocap.takes().count();
        (id == TAKES && count > 0).then(|| count.to_string())
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let who = self.ready(cx);
        self.keys(cx, matches!(id, TIMELINE | JOINS));
        if id == WHO {
            // The Pose page's picker: it is his page's character too.
            let studio = &mut *cx.studio;
            return pose::choose(cx.ui, cx.app, cx.gpu, &mut studio.map_list, &mut studio.pose);
        }
        let _tight = cx.ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        match id {
            CAMERA => self.lists.cameras(cx),
            TAKES => self.lists.takes(cx, &who),
            CLIPS => self.clips.show(cx),
            JOINS => self.joins.show(cx),
            YOU => self.side.you(cx, &who, &mut self.pictures),
            CLEAN => self.side.clean(cx, self.tracks.foot()),
            PUT => self.side.put(cx, &who),
            RECORDING => self.tracks.recording(cx),
            TIMELINE => self.tracks.timeline(cx),
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        let ui = cx.ui;
        let bench = &cx.app.mocap;
        let (words, does) = Step::PutIn.words();
        let done = Button::new("mocap-next", words, does).tone(Tone::Primary).beside_field();
        let take = match bench.step {
            // The one that is recorded, or the next that will be.
            Step::Record => format!("Take {} of {}", bench.next_take(), bench.name),
            _ => String::new(),
        };
        let cleans = bench.step == Step::CleanUp;
        let right = if cleans { done.natural(ui) } else { ui.calc_text_size(&take)[0].ceil() };
        bar::tools(ui, "mocap-more", cx.room[0], right, |end, _| match end {
            bar::End::Left => self.left(cx),
            bar::End::Right if cleans => {
                if done.show(ui) {
                    act(cx.app, &Act::Step { step: Step::PutIn });
                }
            }
            bar::End::Right if !take.is_empty() => bar::word(ui, &take),
            bar::End::Right => {}
        });
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        let who = self.ready(cx);
        self.keys(cx, false);
        let room = cx.room;
        match cx.app.mocap.step {
            Step::SetUp => self.pictures.camera(cx),
            Step::Record | Step::CleanUp => self.pictures.both(cx, &who),
            Step::PutIn => self.pictures.copy(cx, &who, room),
        }
    }

    fn status(&self, app: &App) -> Status {
        let bench = &app.mocap;
        let mut cells = Vec::new();
        let mut cell = |id, words: String, does, acts| cells.push(Cell { id, words, does, acts });
        match bench.step {
            Step::SetUp | Step::Record => {
                if bench.busy() {
                    cell("mocap-now", format!("Recording take {}", bench.next_take()), "What it is called when it is kept", false);
                }
                let does = if bench.edits.now().pictures { "They are kept in files beside the takes, as you asked, and never sent anywhere" } else { "They are not written to a file and never sent anywhere. Only where your joints were is kept" };
                cell("mocap-private", WORDS.private.to_owned(), does, false);
            }
            Step::PutIn => {
                let clips = bench.put.written.len();
                if clips > 0 {
                    cell("mocap-changed", format!("{clips} clip{} changed", if clips == 1 { "" } else { "s" }), "In your package, from this page. Put the old one back takes them out", false);
                }
            }
            Step::CleanUp => {
                if let Some(taken) = bench.taken() {
                    let frame = taken.at(bench.head) + 1;
                    cell("mocap-frame", format!("frame {frame} of {}", taken.take.frames.len()), "Where the playhead is. Press to go to the start", true);
                    cell("mocap-take", format!("Take {}", taken.id), "The take in front", false);
                }
            }
        }
        let hint = match &bench.said {
            Some(Ok(words) | Err(words)) => words.clone(),
            None => hint(app),
        };
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "mocap-frame" {
            go(cx.app, 0.0);
        }
    }
}

/// What to do now.
fn hint(app: &App) -> String {
    let bench = &app.mocap;
    match bench.step {
        Step::SetUp => "Stand where the camera sees all of you, then press Space.".to_owned(),
        Step::Record if bench.busy() => "Act it out. Space stops, Esc throws this take away.".to_owned(),
        Step::Record => "Space counts to five and records. Every recording is a take.".to_owned(),
        Step::CleanUp => "Drag the end of a green bar to say when the foot lands or lifts. G goes to the next guess, L says it looks right, F fixes it by hand.".to_owned(),
        Step::PutIn => {
            let name = app.pose.character.as_ref().map_or("your package".to_owned(), |c| format!("{} in your package", short_name(&c.name)));
            format!("Save gives the clip to {name}. The clip on your disc is left as it is.")
        }
    }
}
