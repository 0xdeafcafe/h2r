//! The lists at the left: the cameras and a video in place of one, and the
//! takes, with how the next is recorded or what of the one in front was
//! guessed, said and heard.

use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::{StyleVar, TextureId, Ui};

use super::super::live_picture::LivePicture;
use super::super::model::parts::{property, tools};
use super::super::parts::{fact, inset, says, words_in};
use super::pictures::{RECORD, beside};
use super::{OUT, act, guesses, next_guess, secs, show_guess, side};
use crate::app::App;
use crate::app::faces::{Act, From, LONGEST, Step, VIDEOS, Voice};
use crate::app::lips::Showing;
use crate::ui::kit::button::{Button, Tool, check};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::area;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Pad;
use crate::ui::kit::row::{Row, group};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::kit::{bar, form, tabs};
use crate::ui::shell::Cx;

const NO_DIALOG: &str = "There is no file dialog here: face.do's video takes a file";
/// The picture of a take in its row, and how high that row is.
const THUMB: [f32; 2] = [68.0, 52.0];
const WORDS_H: f32 = 44.0;
/// How long nothing is typed before the words are fitted again.
const STOPPED: f64 = 0.6;

#[derive(Default)]
pub(super) struct Lists {
    thumbs: BTreeMap<u32, LivePicture<u32>>,
    /// The line the thumbnails are of.
    of: Option<map::TagId>,
    /// The bands a press opened or folded.
    open: BTreeMap<&'static str, bool>,
    /// What is typed under The words, of which line, and when.
    typed: Option<(map::TagId, String, f64)>,
}

/// Ask for a video and make a take of it.
fn video(cx: &mut Cx<'_, '_>) {
    let dialog = crate::ui::file_dialog::FileDialog::new().set_title("A video of your face").add_filter("Video", &VIDEOS);
    if let Some(file) = dialog.pick_file() {
        act(cx.app, &Act::Video { file });
    }
}

impl Lists {
    fn band(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str) -> bool {
        let open = self.open.entry(id).or_insert(true);
        form::band(ui, id, words, note, open);
        *open
    }

    /// The cameras, and a video in place of one.
    pub(super) fn cameras(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let busy = cx.app.faces.busy().then_some(OUT);
        tools(ui, || {
            let bench = &cx.app.faces;
            let on = bench.looking();
            let (name, does) = if on {
                ("Turn the camera off", "Lets go of it and of the microphone")
            } else {
                ("Turn the camera on", "Shows what it sees, and listens. Nothing is recorded yet")
            };
            if Tool::new("face-look", Icon::Camera, name, does).switch(on).off(busy.or_else(|| bench.no_camera())).show(ui) {
                act(cx.app, &Act::Look { on: !on });
            }
            bar::next(ui);
            if Tool::new("face-refresh", Icon::Refresh, "Refresh", "Looks for cameras again").off(busy).show(ui) {
                act(cx.app, &Act::Cameras {});
            }
        });
        let room = [cx.room[0], (cx.room[1] - size::PANE_TOOLS).max(size::ROW)];
        let mut asked = None;
        let mut open = false;
        scroll(ui, "##face-cameras", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let bench = &cx.app.faces;
            group(ui, "Cameras");
            for camera in bench.cameras.iter().flatten() {
                let on = matches!(&bench.from, Some(From::Camera(c)) if c.id == camera.id);
                let note = if on && bench.looking() { "on" } else { "" };
                let id = format!("face-camera-{}", camera.id);
                if Row::new(&id, &camera.name).icon(Icon::Camera).note(note).selected(on, cx.focused).does("Reads your face with this camera").off(busy).show(ui).clicked {
                    asked = Some(Act::Camera { id: camera.id.clone() });
                }
            }
            if bench.cameras.as_ref().is_some_and(Vec::is_empty) {
                words_in(ui, "None was found. Connect one, then Refresh.");
            }
            group(ui, "Microphone");
            words_in(ui, bench.microphone.as_deref().unwrap_or("None was found. A take has no voice without one."));
            group(ui, "Or a video");
            let name = match &bench.from {
                Some(from @ From::Video(_)) => from.name(),
                _ => "Video file\u{2026}".to_owned(),
            };
            let off = busy.or((!cx.studio.dialogs).then_some(NO_DIALOG));
            let does = "Makes a take of a video of your face, up to a minute. One let go over the window does too";
            open = Row::new("face-video", &name).subtitle("MP4 or MOV").icon(Icon::Film).does(does).off(off).show(ui).clicked;
        });
        if let Some(what) = asked {
            act(cx.app, &what);
        }
        if open {
            video(cx);
        }
    }

    /// A small picture of every take that has some.
    fn pictures(&mut self, cx: &mut Cx<'_, '_>, line: &Showing) -> BTreeMap<u32, TextureId> {
        let gpu = &mut *cx.gpu;
        if self.of != Some(line.id) {
            for (_, mut was) in std::mem::take(&mut self.thumbs) {
                was.clear(gpu);
            }
            self.of = Some(line.id);
        }
        let shown: Vec<(u32, usize)> = cx.app.faces.takes().filter_map(|t| Some((t.id, t.picture(t.length() * 0.5)?))).collect();
        let kept: BTreeSet<u32> = shown.iter().map(|(id, _)| *id).collect();
        for (_, mut gone) in self.thumbs.extract_if(.., |id, _| !kept.contains(id)) {
            gone.clear(gpu);
        }
        for (id, n) in shown {
            let thumb = self.thumbs.entry(id).or_default();
            if !thumb.is(&id)
                && let Some(p) = beside(cx.app, id, n)
            {
                let _shown = thumb.put(gpu, id, [p.width(), p.height()], &p);
            }
        }
        self.thumbs.iter().filter_map(|(id, thumb)| Some((*id, thumb.shown()?.0))).collect()
    }

    /// The takes, and under them what the page is for.
    pub(super) fn takes(&mut self, cx: &mut Cx<'_, '_>, line: &Showing) {
        let ui = cx.ui;
        let thumbs = self.pictures(cx, line);
        self.take_tools(cx);
        let room = [cx.room[0], (cx.room[1] - size::PANE_TOOLS).max(size::ROW)];
        let mut pick = None;
        scroll(ui, "##face-takes", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let bench = &cx.app.faces;
            let busy = bench.busy();
            if bench.takes().next().is_none() && !busy {
                words_in(ui, "No takes yet. Every recording is one, and all of them are kept.");
            }
            let front = bench.taken().map(|t| t.id);
            let best = bench.doc().and_then(|d| d.edits.now().best);
            for taken in bench.takes() {
                let (id, name) = (format!("face-take-{}", taken.id), format!("Take {}", taken.id));
                let long = format!("{:.1} s", taken.length());
                let note = if best == Some(taken.id) { format!("best, {long}") } else { long };
                let words = taken.words();
                let row = Row::new(&id, &name).subtitle(&words).note(&note).icon(Icon::Film).picture_in(thumbs.get(&taken.id).copied(), THUMB).pitch(THUMB[1] + space::EDGE);
                if row.selected(front == Some(taken.id) && !busy, cx.focused).does("Puts it in front").off(busy.then_some(OUT)).show(ui).clicked {
                    pick = Some(taken.id);
                }
            }
            if busy {
                let name = format!("Take {}", bench.next_take());
                let words = if bench.recording() { format!("{:.1} s so far", bench.so_far().0) } else { "Starts after the count".to_owned() };
                let _row = Row::new("face-take-now", &name).subtitle(&words).note("Recording").icon(Icon::Record).selected(true, cx.focused).does("It is kept when it stops").show(ui);
            }
            let step = bench.step;
            match step {
                Step::SetUp | Step::Record => {
                    self.this_take(ui, cx.app, line);
                    side::sees(ui, cx.app, &mut |id, words| self.band(ui, id, words, ""));
                }
                Step::CleanUp => {
                    self.guessed(ui, cx.app);
                    self.words(ui, cx.app, line);
                    self.voice(ui, cx.app);
                }
                Step::PutIn => {}
            }
        });
        if let Some(take) = pick {
            act(cx.app, &Act::Take { take });
        }
    }

    fn take_tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let front = app.faces.taken().map(|t| t.id);
        let busy = app.faces.busy().then_some(OUT);
        let none = busy.or(front.is_none().then_some(super::NO_TAKE));
        tools(ui, || {
            let playing = app.faces.playing;
            let (icon, name) = if playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
            if Tool::new("face-take-play", icon, name, "Plays the take with the voice that is kept").off(none).show(ui) {
                act(app, &Act::Play {});
            }
            bar::next(ui);
            let best = front.is_some() && app.faces.doc().is_some_and(|d| d.edits.now().best == front);
            if Tool::new("face-best", Icon::Star, "The best one", "Marks the take in front. It is the one that opens next time").switch(best).off(none).show(ui)
                && let Some(take) = front
            {
                act(app, &Act::Best { take });
            }
            bar::next(ui);
            if Tool::new("face-remove", Icon::Delete, "Take it off the list", "The take in front goes. Undo brings it back").off(none).show(ui)
                && let Some(take) = front
            {
                act(app, &Act::Remove { take });
            }
            bar::gap(ui);
            let off = busy.or_else(|| app.faces.no_camera());
            if Button::new("face-again", "Record another", RECORD).icon(Icon::Record).beside_field().off(off).show(ui) {
                act(app, &Act::Record {});
            }
        });
    }

    /// What the next take is recorded with.
    fn this_take(&mut self, ui: &Ui, app: &mut App, line: &Showing) {
        if !self.band(ui, "face-this-take", "This take", "") {
            return;
        }
        let from = app.faces.from.as_ref().map_or_else(|| "None yet".to_owned(), From::name);
        fact(ui, "face-with", "Camera", "Pick another under Camera", &from);
        let heard = app.faces.microphone.clone().unwrap_or_else(|| "None was found".to_owned());
        fact(ui, "face-heard-by", "Microphone", "The one macOS has as its input. Its Sound settings change it", &heard);
        let who = super::speaker(app).map_or_else(|| "Nobody known".to_owned(), |(_, name)| name);
        fact(ui, "face-whose", "Character", "Whose face it goes on. Set up has another under Speaker", &who);
        fact(ui, "face-line", "Line", "The sound this page is of", line.name());
        let mut on = app.faces.hush;
        let does = "It stops when you have said something and then nothing for a while. Space stops it too";
        let tip = Tip::new("Stops by itself", does);
        property(ui, "face-hush-row", tip, "", None, |_| {
            if check(ui, "face-hush", &Tip::new("when you stop talking", does), &mut on, false, None) {
                act(app, &Act::Hush { on });
            }
        });
        fact(ui, "face-longest", "The longest", "It stops by itself then, and keeps the take", &format!("{LONGEST:.0} s"));
    }

    fn guessed(&mut self, ui: &Ui, app: &mut App) {
        let Some(taken) = app.faces.taken().cloned() else { return };
        if !self.band(ui, "face-guessed", "Camera guessed", &taken.guesses.len().to_string()) {
            return;
        }
        if taken.guesses.is_empty() {
            words_in(ui, if taken.heard().is_some() { "Nothing: your mouth was seen all through." } else { "The take is being read." });
            return;
        }
        let left = guesses(app);
        let here = super::guess_here(app);
        let mut to = None;
        for guess in taken.guesses.iter() {
            let fine = !left.contains(guess);
            let (id, name) = (format!("face-guess-{}", guess.from), format!("Mouth, {}", guess.why.words()));
            let note = format!("{:.1} s", secs(guess.from));
            let (icon, does) = if fine { (Icon::Done, "You said it looks right") } else { (Icon::Warning, "It was not seen here, so its place is a guess") };
            if Row::new(&id, &name).icon(icon).note(&note).selected(here == Some(*guess), true).does(does).show(ui).clicked {
                to = Some(*guess);
            }
        }
        if let Some(guess) = to {
            show_guess(app, guess);
        }
        let none = left.is_empty().then_some("You looked at all of them");
        if Row::new("face-next-one", "The next one").icon(Icon::Forward).does("G goes there too").off(none).show(ui).clicked {
            next_guess(app);
        }
    }

    /// What is said, which the shapes of the words come from.
    fn words(&mut self, ui: &Ui, app: &mut App, line: &Showing) {
        if !self.band(ui, "face-words", "The words", "") {
            return;
        }
        let now = ui.time();
        self.typed.take_if(|t| t.0 != line.id);
        let said = app.faces_text();
        let mut text = self.typed.as_ref().map_or_else(|| said.clone(), |t| t.1.clone());
        let tip = Tip::new("The words", "What you say. They are fitted to your voice again as you stop typing. The line's own words stay as they are");
        let pad = Pad { top: space::GROUP, bottom: space::EDGE, ..Pad::sides(space::EDGE, 0.0) };
        if inset(ui, pad, |w| area(ui, "face-said", tip, &mut text, [w, WORDS_H])) {
            self.typed = Some((line.id, text, now));
        }
        if let Some((.., last)) = &self.typed {
            if now - last > STOPPED || !ui.is_any_item_active() {
                let text = self.typed.take().map(|t| t.1).unwrap_or_default();
                if text != said {
                    act(app, &Act::Words { text });
                }
            } else {
                crate::perf::keep_drawing("words typed");
            }
        }
        if let Some(why) = app.faces_unfit() {
            says(ui, Level::Warning, &format!("They are nowhere in the take yet. {why}"));
        }
    }

    /// Whose voice the line keeps.
    fn voice(&mut self, ui: &Ui, app: &mut App) {
        if !self.band(ui, "face-voice", "The voice", "") {
            return;
        }
        let who = super::speaker(app).map_or_else(|| "The line's".to_owned(), |(_, name)| format!("{name}'s"));
        let voices = [Voice::Yours, Voice::Line];
        let now = app.faces.doc().map(|d| d.edits.now().voice).unwrap_or_default();
        let on = voices.iter().position(|v| *v == now).unwrap_or(1);
        let words = [("Yours", "Plays the take with your own voice here. It does not go into the line from here yet"), (who.as_str(), "The line keeps the voice it has, and your lips are timed to it")];
        let ids = ["face-voice-yours", "face-voice-line"];
        if let Some(n) = inset(ui, Pad::sides(space::EDGE, space::ICON), |w| tabs::named_choices(ui, "face-voice", &ids, &words, &[], on, Some(w))).filter(|n| *n != on) {
            act(app, &Act::Voice { voice: voices[n] });
        }
        fact(ui, "face-timed-to", "Timed to", "Each word of yours goes to where that voice says it", "the voice you keep");
    }
}
