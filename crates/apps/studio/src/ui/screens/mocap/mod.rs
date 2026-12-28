//! Acting a movement out for a character (docs/apps/studio/mocap.md): where
//! the camera and the character are chosen, the recording, what is cleaned
//! of a take and the clip it becomes. The two pictures are in [`pictures`],
//! the lists at the left in [`lists`], what is said and set at the right in
//! [`side`], and what is over time in [`tracks`].
//!
//! What it shows and does is the app's (`app::mocap`), which `mocap.view`
//! and `mocap.do` work on too.

mod lists;
mod pictures;
mod side;
mod tracks;

use std::rc::Rc;

use dear_imgui_rs::{Key, MouseButton, StyleVar, Ui};
use mocap::FPS;

use super::model::free;
use crate::app::mocap::{Act, Step, Taken};
use crate::app::shell::Page;
use crate::app::App;
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::ui::kit::two_up::Names;
use crate::ui::kit::{bar, tabs};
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

/// How tall the panes at the foot start.
const WHO_H: f32 = 232.0;
const RECORDING_H: f32 = 156.0;
const TIMELINE_H: f32 = 260.0;

const VIEWS: Names<'static> = Names([
    ("Side by side", "You and the character next to each other. Drag the line between them"),
    ("Overlaid", "The character standing where you are, as large as you. The slider goes from you to him"),
    ("You big", "You over the page, the character small in a corner. Click the small one to swap them"),
    ("Character big", "The character over the page, you small in a corner. Click the small one to swap them"),
]);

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

/// Put the playhead at `at` seconds of the take in front.
fn go(app: &mut App, at: f32) {
    let long = app.mocap.taken().map_or(0.0, Taken::length);
    app.mocap.head = at.clamp(0.0, long);
}

/// Play the take, or stop. At its end it starts again.
fn toggle(app: &mut App) {
    let Some(long) = app.mocap.taken().map(Taken::length) else { return };
    let bench = &mut app.mocap;
    bench.playing = !bench.playing;
    if bench.playing && bench.head >= long - 0.5 / FPS as f32 {
        bench.head = bench.range.map_or(0.0, |r| r[0]);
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

#[derive(Default)]
pub(in crate::ui) struct Mocap {
    who: Option<(usize, Rc<Who>)>,
    pictures: pictures::Pictures,
    lists: lists::Lists,
    side: side::Side,
    tracks: tracks::Tracks,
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
        if !ui.is_mouse_down(MouseButton::Left) && !ui.is_any_item_active() && (self.side.let_go() | self.tracks.let_go()) {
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
        if pressed(ui, Key::G) {
            next_guess(app);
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
                let at = ((app.mocap.head * FPS as f32).round() + by) / FPS as f32;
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
        bar::gap(ui);
        if Tool::new("mocap-bones", Icon::Bone, "Bones", "Shows the bones over you and over him").switch(app.mocap.bones).key(Bound::Panel("Show the bones")).show(ui) {
            app.mocap.bones = !app.mocap.bones;
        }
        bar::next(ui);
        let does = "Shows both as in a mirror: your left is at the left. The clip keeps left and right as they are";
        if Tool::new("mocap-mirror", Icon::Mirror, "Mirror", does).switch(app.mocap.mirror).key(Bound::Panel("Left is right, as in a mirror")).show(ui) {
            app.mocap.mirror = !app.mocap.mirror;
        }
    }

    /// On to the next part.
    fn right(ui: &Ui, app: &mut App, on: Option<&Button<'_>>) {
        let (Some(button), Some(to)) = (on, after(app.mocap.step)) else { return };
        if button.show(ui) {
            act(app, &Act::Step { step: to });
        }
    }
}

/// The part after `step`.
fn after(step: Step) -> Option<Step> {
    let at = Step::ALL.iter().position(|s| *s == step)?;
    Step::ALL.get(at + 1).copied()
}

/// Why the part `step` cannot be gone to.
fn not_yet(app: &App, step: Step) -> Option<&'static str> {
    match step {
        Step::SetUp | Step::Record => None,
        _ if app.mocap.busy() => Some(OUT),
        _ => app.mocap.takes().next().is_none().then_some("Record a take first"),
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
                Pane::new(YOU, "You", Icon::Players, Place::Right).size(size::RIGHT.0),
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
            ],
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let count = app.mocap.takes().count();
        (id == TAKES && count > 0).then(|| count.to_string())
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let who = self.ready(cx);
        self.keys(cx, id == TIMELINE);
        if id == WHO {
            // The Pose page's picker: it is his page's character too.
            let studio = &mut *cx.studio;
            return pose::choose(cx.ui, cx.app, cx.gpu, &mut studio.map_list, &mut studio.pose);
        }
        let _tight = cx.ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        match id {
            CAMERA => self.lists.cameras(cx),
            TAKES => self.lists.takes(cx),
            CLIPS => self.lists.clips(cx),
            YOU => self.side.you(cx, &who, &mut self.pictures),
            CLEAN => self.side.clean(cx),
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
        let next = after(cx.app.mocap.step);
        let words = next.map(Step::words);
        let button = words.zip(next).map(|((words, does), next)| {
            // Record is the thing to do there, not going on.
            let tone = if next == Step::PutIn { Tone::Primary } else { Tone::Plain };
            Button::new("mocap-next", words, does).tone(tone).beside_field().off(not_yet(cx.app, next))
        });
        let right = button.as_ref().map_or(0.0, |b| b.natural(ui));
        bar::tools(ui, "mocap-more", cx.room[0], right, |end, _| match end {
            bar::End::Left => self.left(cx),
            bar::End::Right => Self::right(ui, cx.app, button.as_ref()),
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
                cell("mocap-private", "Pictures stay on this Mac".to_owned(), "They are never written to a file and never sent anywhere. Only where your joints were is kept", false);
            }
            Step::CleanUp | Step::PutIn => {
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
        Step::CleanUp => "Drag the end of a green bar to say when the foot lands or lifts. G goes to the next guess.".to_owned(),
        Step::PutIn => {
            let name = app.pose.character.as_ref().map_or("your package".to_owned(), |c| format!("{} in your package", short_name(&c.name)));
            format!("Save gives the clip to {name}. The clip on your disc is left as it is.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_leads_to_the_next() {
        assert_eq!(after(Step::SetUp), Some(Step::Record));
        assert_eq!(after(Step::CleanUp), Some(Step::PutIn));
        assert_eq!(after(Step::PutIn), None);
    }

    #[test]
    fn nothing_is_cleaned_before_there_is_a_take() {
        let app = App::default();
        assert_eq!(not_yet(&app, Step::Record), None);
        assert_eq!(not_yet(&app, Step::CleanUp), Some("Record a take first"));
    }
}
