//! The Sound: tracks of waveforms to cut, mix and put into a sound of the
//! game (docs/apps/studio/design/sound.md). The document is the tracks
//! ([`tracks`]) under the tools ([`tools`]), and at the right is what is
//! picked, where the sound goes and how it is heard there ([`side`]).
//!
//! Everything it does to the sound is an [`Edit`], as `mix.*`'s calls are.

mod chain;
mod disc;
mod effects;
mod game;
mod line;
mod pencil;
mod pieces;
mod record;
mod side;
mod tools;
mod tracks;
mod tree;
mod wave;

use std::collections::BTreeMap;

use dear_imgui_rs::{FocusedFlags, Key, MouseButton, PopupQueryFlags, Ui};
use sound_edit::Project;
use sound_edit::envelope::Shape;
use sound_edit::project::{Change, Loop, On, Ripple};

use crate::app::mixes::{Edit, Lines, Look, MixAction, SoundPage, TrackSet};
use crate::app::shell::{Doc, Page};
use crate::app::{Action, App};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::timeline::Item;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::{drag, feedback, keys as kit_keys, menu};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const PROPERTIES: &str = "properties";
const EFFECTS: &str = "effects";
const MICROPHONE: &str = "sound-microphone";
const CLEANUP: &str = "sound-cleanup";
const MENU: &str = "##sound-menu";
/// The key that turns a track's spectrogram on, by its words.
const SPECTROGRAM: &str = "The picked track's spectrogram, or its waveform";
/// The key of Record, by its words.
const RECORD: &str = "The microphone, then a take, then its end";
/// Where a sound is brought to, dBFS.
const EVEN: f64 = -1.0;

/// The step of Undo that a drag, or a field in hand, makes.
#[derive(Default)]
struct Held {
    last: u64,
    run: Option<u64>,
}

impl Held {
    /// The step of what is in hand now.
    fn run(&mut self) -> u64 {
        if let Some(run) = self.run {
            return run;
        }
        let run = self.fresh();
        self.run = Some(run);
        run
    }

    /// A step of its own.
    fn fresh(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// Nothing is in hand any more: the next change is a step of its own.
    fn settle(&mut self, ui: &Ui) {
        if !ui.is_mouse_down(MouseButton::Left) && !ui.is_any_item_active() {
            self.run = None;
        }
    }
}

/// Change how sound `id` is looked at: no step of Undo.
fn look(app: &mut App, id: u64, change: impl FnOnce(&mut Look)) {
    if let Ok(mix) = app.mixes.get_mut(id) {
        change(&mut mix.look);
    }
}

/// Show the spectrogram of track `track`, or its waveform again.
fn heard(app: &mut App, id: u64, track: u64) {
    look(app, id, |l| {
        if !l.spectrograms.remove(&track) {
            l.spectrograms.insert(track);
        } else {
            l.spectrogram_with_wave.remove(&track);
        }
    });
}

fn act(action: MixAction) -> Action {
    Action::Mix(action)
}

/// `edit` of sound `mix`, as a frame of step `run` or a step of its own.
fn edit(mix: u64, edit: Edit, run: Option<u64>) -> Action {
    act(MixAction::Edit { mix, edit: Box::new(edit), run })
}

/// The same from the pointer or a key.
fn ask(cx: &mut Cx<'_, '_>, mix: u64, one: Edit) {
    use crate::app::interact::{ClipAction, PasteTo, Source};
    let action = match one {
        Edit::Copy(on) => ClipAction::Copy(Source::Sound { id: mix, on }),
        Edit::Cut(on) => ClipAction::Cut(Source::Sound { id: mix, on }),
        Edit::Paste { at, track, ripple } => ClipAction::Paste {
            to: PasteTo::Sound { id: mix, at, track, ripple },
            system: crate::ui::interact::system_text(cx.ui),
        },
        other => return cx.actions.push(edit(mix, other, None)),
    };
    cx.actions.push(Action::Clipboard(action));
}

fn says_db(db: f64) -> String {
    format!("{db:+.1} dB")
}

/// `frames` as minutes, seconds and thousandths.
fn says_time(frames: u64, rate: u32) -> String {
    let ms = frames * 1000 / u64::from(rate.max(1));
    format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

/// The sound `app` has in front.
fn front(app: &App) -> Option<u64> {
    match app.front_page() {
        Page::Doc(Doc::Sound(id)) => Some(id),
        _ => None,
    }
}

/// Whether the keyboard is the Sound's.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    use crate::ui::interact;
    front(app).is_some() && interact::pane_context(app.front_page(), interact::focused()).is_none()
}

/// Whether a stretch or a clip of sound `id` is picked.
fn picked(app: &App, id: u64) -> bool {
    app.mixes.get(id).is_ok_and(|m| m.stretch.is_some() || !m.picked.is_empty())
}

fn play(cx: &mut Cx<'_, '_>, id: u64) {
    let playing = cx.app.mix_playing() == Some(id);
    // Shift leaves the playhead where the sound has got to.
    let stay = cx.ui.io().key_shift();
    cx.actions.push(act(if playing { MixAction::Stop { stay } } else { MixAction::Play(id) }));
}

/// Take what is picked out, or with Shift leave silence there.
fn remove(cx: &mut Cx<'_, '_>, id: u64) {
    if picked(cx.app, id) {
        let ripple = if cx.ui.io().key_shift() { Ripple::Off } else { Ripple::Tracks };
        ask(cx, id, Edit::Remove { on: None, ripple });
    }
}

/// Play it over again, or once.
fn repeat(app: &mut App, id: u64) {
    if let Ok(mix) = app.mixes.get_mut(id) {
        mix.repeat = !mix.repeat;
    }
    app.mix_follow(id);
}

/// Pick all of it.
fn pick_all(app: &mut App, id: u64) {
    if let Ok(mix) = app.mixes.get_mut(id) {
        mix.stretch = tracks::all(mix.project());
        mix.picked.clear();
    }
    app.mix_follow(id);
}

/// Turn the picked track off or on, or play it alone.
fn track(cx: &mut Cx<'_, '_>, id: u64, set: impl FnOnce(&sound_edit::project::Track) -> TrackSet) {
    let one = cx.app.mixes.get(id).ok().and_then(|mix| {
        let track = mix.lane.and_then(|t| mix.project().track(t).ok()).or(mix.project().tracks.first())?;
        Some(Edit::Track { track: track.id, set: set(track) })
    });
    if let Some(one) = one {
        ask(cx, id, one);
    }
}

fn mute(cx: &mut Cx<'_, '_>, id: u64) {
    track(cx, id, |t| TrackSet { mute: Some(!t.mute), ..TrackSet::default() });
}

fn alone(cx: &mut Cx<'_, '_>, id: u64) {
    track(cx, id, |t| TrackSet { solo: Some(!t.solo), ..TrackSet::default() });
}

/// The picked clips to the track over them, or under them.
fn to_row(cx: &mut Cx<'_, '_>, id: u64, rows: i64) {
    let clips = cx.app.mixes.get(id).map(|m| m.picked.clone()).unwrap_or_default();
    if !clips.is_empty() {
        ask(cx, id, Edit::Move { clips, by: 0, rows, ripple: Ripple::Off });
    }
}

/// Ask for a sound's file and put it on the picked track, at the playhead.
/// The page's picker hands it over some frames later.
#[cfg(not(feature = "native"))]
fn import(cx: &mut Cx<'_, '_>, id: u64) {
    let (track, at) = cx.app.mixes.get(id).map_or((None, 0), |m| (m.lane, m.head));
    cx.app.pick_sound(Some((id, track, at)));
}

/// Ask for a sound's file and put it on the picked track, at the playhead.
#[cfg(feature = "native")]
fn import(cx: &mut Cx<'_, '_>, id: u64) {
    if !cx.studio.dialogs {
        cx.app.info("There is no file dialog here: mix.source takes the path");
        return;
    }
    let file = crate::ui::file_dialog::FileDialog::new().set_title("Import a sound").add_filter("Sound", &["wav", "WAV", "flac", "FLAC"]).pick_file();
    if let Some(file) = file {
        let (track, at) = cx.app.mixes.get(id).map_or((None, 0), |m| (m.lane, m.head));
        cx.actions.push(act(MixAction::Import { mix: id, file, track, at }));
    }
}

/// Set one end of the part that repeats at the playhead.
fn mark(cx: &mut Cx<'_, '_>, id: u64, start: bool) {
    let Ok(mix) = cx.app.mixes.get(id) else { return };
    let head = cx.app.mix_head(id);
    let was = mix.project().loop_points.unwrap_or(Loop { from: 0, to: mix.end() });
    let part = if start { Loop { from: head, ..was } } else { Loop { to: head, ..was } };
    if part.from < part.to {
        ask(cx, id, Edit::Repeat(Some(part)));
    }
}

fn pressed(ui: &Ui, key: Key) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

#[derive(Default)]
pub(super) struct Sound {
    disc: disc::Disc,
    /// How each open sound is looked at.
    views: BTreeMap<u64, tracks::View>,
    held: Held,
    tools: tools::Tools,
    side: side::Side,
    /// What the menu that is open is of, and the time it was asked at.
    menu: (Option<Item>, f32),
    pencil: pencil::Pencil,
    pencil_open: Option<u64>,
    effects: BTreeMap<u64, effects::Effects>,
    record: record::Record,
    game: game::Game,
}

impl Sound {
    fn view(&mut self, id: u64) -> &mut tracks::View {
        self.views.entry(id).or_default()
    }

    fn page(app: &App, id: u64) -> SoundPage {
        app.mixes.get(id).map(|m| m.look.page).unwrap_or_default()
    }

    fn turn(&mut self, cx: &mut Cx<'_, '_>, id: u64, page: SoundPage, record: bool) {
        if page != SoundPage::Record && cx.app.mix_recorder(id).is_some_and(|r| r.is_taking()) {
            return;
        }
        look(cx.app, id, |l| l.page = page);
        if record {
            self.record.press(cx, id);
        }
    }

    /// The page's keys (`app::shortcuts`, "Sound"). The timeline answers
    /// its own while it has the keyboard: `theirs`.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, theirs: bool) {
        let ui = cx.ui;
        let io = ui.io();
        let busy = io.want_text_input() || ui.is_any_item_active() || ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP) || self.view(id).span.held() || drag::carrying();
        if busy || !has_keys(cx.app) {
            return;
        }
        let some = picked(cx.app, id);
        if io.key_super() || io.key_ctrl() {
            if io.key_alt() || io.key_shift() {
                return;
            }
            if pressed(ui, Key::A) {
                pick_all(cx.app, id);
            }
            use crate::ui::interact;
            if let Some(action) = interact::clipboard_key(ui).and_then(|command| interact::sound_clip(ui, id, command)) {
                cx.actions.push(action);
            }
            if ui.is_key_pressed(Key::D) && some && !theirs {
                ask(cx, id, Edit::Double(None));
            }
            if pressed(ui, Key::B) {
                ask(cx, id, Edit::Split { clips: None, at: None });
            }
            if pressed(ui, Key::I) {
                import(cx, id);
            }
            return;
        }
        if io.key_alt() {
            for (key, rows) in [(Key::UpArrow, -1), (Key::DownArrow, 1)] {
                if theirs && ui.is_key_pressed(key) {
                    to_row(cx, id, rows);
                }
            }
            return;
        }
        if theirs && crate::ui::kit::rename::pressed(ui) && !self.view(id).has_points() {
            self.side.rename(cx, id);
        }
        let taking = cx.app.mix_recorder(id).is_some_and(|r| r.is_taking());
        if pressed(ui, Key::Space) && !theirs && !kit_keys::steering() {
            if taking { side::leave(cx, id) } else { play(cx, id) }
        }
        if (pressed(ui, Key::Delete) || pressed(ui, Key::Backspace)) && !theirs {
            remove(cx, id);
        }
        if io.key_shift() {
            if pressed(ui, Key::R) && cfg!(feature = "native") {
                self.turn(cx, id, SoundPage::Record, true);
            }
            return;
        }
        if pressed(ui, Key::D) {
            let drawing = cx.app.mixes.get(id).is_ok_and(|m| m.look.pencil);
            if drawing || pencil::available(cx.app, id).is_none() {
                look(cx.app, id, |l| l.pencil = !drawing);
            }
        }
        if pressed(ui, Key::Escape) {
            if cx.app.mix_recorder(id).is_some() {
                side::leave(cx, id);
            } else if cx.app.mix_playing() == Some(id) {
                cx.actions.push(act(MixAction::Stop { stay: false }));
            } else if let Ok(mix) = cx.app.mixes.get_mut(id) {
                mix.stretch = None;
                mix.picked.clear();
                self.view(id).drop_points();
            }
        }
        if pressed(ui, Key::V) {
            look(cx.app, id, |l| l.lines = l.lines.next());
        }
        if pressed(ui, Key::G) {
            let track = cx.app.mixes.get(id).ok().and_then(|m| m.lane).or(project.tracks.first().map(|t| t.id));
            if let Some(track) = track {
                heard(cx.app, id, track);
            }
        }
        if pressed(ui, Key::L) {
            repeat(cx.app, id);
        }
        if pressed(ui, Key::J) {
            side::join(cx, id);
        }
        if pressed(ui, Key::T) {
            ask(cx, id, Edit::AddTrack { name: None });
        }
        if project.tracks.is_empty() {
            return;
        }
        for (key, one) in [
            (Key::LeftBracket, Change::FadeIn { shape: Shape::Linear }),
            (Key::RightBracket, Change::FadeOut { shape: Shape::Linear }),
            (Key::R, Change::Reverse),
            (Key::N, Change::Level { dbfs: EVEN }),
        ] {
            if pressed(ui, key) {
                ask(cx, id, tracks::change(one));
            }
        }
        if pressed(ui, Key::P) {
            look(cx.app, id, |l| {
                if l.lines == Lines::None {
                    l.lines = Lines::Clips;
                }
            });
            self.view(id).add_point(cx, id, project);
        }
        // A picked volume point has them before the clips.
        let points = self.view(id).has_points();
        for (key, db) in [(Key::UpArrow, 1.0), (Key::DownArrow, -1.0)] {
            if theirs && !points && ui.is_key_pressed(key) {
                ask(cx, id, tracks::change(Change::Volume { db }));
            }
        }
        if pressed(ui, Key::X) {
            ask(cx, id, Edit::Across { on: None, frames: None, shape: Shape::EqualPower });
        }
        if pressed(ui, Key::K) {
            ask(cx, id, Edit::Keep(None));
        }
        if pressed(ui, Key::M) {
            mute(cx, id);
        }
        if pressed(ui, Key::S) {
            alone(cx, id);
        }
        if theirs {
            return;
        }
        for (key, at) in [(Key::Home, 0), (Key::End, project.end())] {
            if pressed(ui, key) {
                cx.actions.push(act(MixAction::Seek { mix: id, at, heard: false }));
            }
        }
        for (key, start) in [(Key::I, true), (Key::O, false)] {
            if pressed(ui, key) {
                mark(cx, id, start);
            }
        }
        if pressed(ui, Key::F) {
            self.view(id).find(project);
        }
    }

    /// The page of a sound with nothing in it.
    fn empty(cx: &mut Cx<'_, '_>, id: u64) {
        let ui = cx.ui;
        let room = cx.room;
        let area = crate::ui::kit::layout::Area::here(ui, room);
        let reading = cx.app.mixes.get(id).is_ok_and(|m| m.reading() > 0);
        let taken = cx.app.mix_recorder(id).filter(|r| r.is_taking()).map(|r| r.seconds());
        if let Some(taken) = taken {
            let words = format!("Recording {}", says_time((taken * 1000.0) as u64, 1000));
            let end = Some(("End the take", "Keeps it", Bound::Panel(RECORD)));
            if feedback::empty_keyed(ui, "sound-recorded", Icon::Record, &words, "It is a clip as soon as it ends", end, room) {
                side::leave(cx, id);
            }
            return;
        }
        if reading {
            feedback::empty(ui, "sound-reading", Icon::Wave, "Reading the sound", "Its waveform shows as soon as it is read", None, room);
        } else {
            use crate::ui::kit::{card::{Card, CHOICE}, layout::{Pad, Stick}, tips::Tip, tokens::{size, space}, words};
            #[cfg(feature = "native")]
            let off = None;
            #[cfg(not(feature = "native"))]
            let off = Some(crate::app::mixes::NOT_HERE);
            let name = cx.app.mixes.get(id).map(|m| m.title()).unwrap_or_default();
            let asked = if name.is_empty() || name.starts_with("New sound") { "What should it sound like?".to_owned() } else { format!("What does {} sound like?", disc::leaf(&name).replace('_', " ")) };
            let from = match cx.app.mix_inputs() {
                (inputs, Some(n), _) => format!("From {}", inputs[n].name),
                (_, None, _) => "From the microphone the system chooses".to_owned(),
            };
            let height = size::ROW + 4.0 * (CHOICE + space::WORD);
            area.pad(Pad::all(space::EDGE)).stick(Stick::Centre, [size::START_CHOICES, height])
                .scroll(ui, "##sound-start", |column| {
                    column.gap(space::WORD);
                    column.put(|_| words::bold_text(ui, &cx.studio.fonts(), &asked));
                    let mut choice = |id, name, note, icon, selected, off| column.put(|width| {
                        Card { id, tip: Tip::new(name, note), note, picture: None, icon, selected, off }
                            .choice(ui, width).clicked
                    });
                    if choice("sound-import", "Bring in a file", "WAV or FLAC. Drop several and each has a track of its own", Icon::Download, true, None) {
                        import(cx, id);
                    }
                    if choice("sound-library", "Start from one in the game", "Drag a sound from the Library onto this page", Icon::Search, false, None) {
                        cx.show_pane("library");
                    }
                    if choice("sound-mic", "Record it here", from.as_str(), Icon::Record, false, off) {
                        look(cx.app, id, |l| l.page = SoundPage::Record);
                        side::press(cx, id);
                    }
                    #[cfg(feature = "native")]
                    let speech = None;
                    #[cfg(not(feature = "native"))]
                    let speech = Some("Open Studio on the desktop to make a spoken line");
                    if choice("sound-voice", "Have it said", "A line in one of your voices", Icon::Mic, false, speech) {
                        #[cfg(feature = "native")]
                        {
                            let voice = cx.app.voices.doc.clone().unwrap_or_else(|| crate::app::voices::ANNOUNCER.into());
                            cx.app.open_voice(&voice);
                        }
                    }
                });
        }
        let (a, b) = area.corners();
        if let Some(what) = drag::land(ui, a, b, tracks::takes)
            && let drag::Cargo::Tag { path, .. } = what.what
        {
            cx.actions.push(act(MixAction::Take { mix: id, sound: path, track: None, at: 0 }));
        }
    }
}

impl Screen for Sound {
    fn id(&self) -> &'static str {
        "sound"
    }

    fn kept_as(&self, app: &App) -> &'static str {
        match front(app).map(|id| Self::page(app, id)) {
            Some(SoundPage::Edit) => "sound-edit",
            Some(SoundPage::Record) => "sound-record",
            Some(SoundPage::Game) => "sound-game",
            None => self.id(),
        }
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        matches!(page, Page::Doc(Doc::Sound(_))) || disc::front(app, page).is_some()
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let Page::Doc(Doc::Sound(id)) = cx.page else { return self.disc.document(cx) };
        let ui = cx.ui;
        let page = Self::page(cx.app, id);
        if page == SoundPage::Edit {
            let layout = self.kept_as(cx.app);
            cx.app.frame.panes.starts(layout, &[Place::Left, Place::Right]);
        }
        self.effects.values_mut().for_each(|effects| effects.release(cx, id));
        self.held.settle(ui);
        match page {
            SoundPage::Record => return self.record.document(cx, id, &mut self.held),
            SoundPage::Game => return self.game.document(cx, id, &mut self.held),
            SoundPage::Edit => {}
        }
        for (gone, _) in self.views.extract_if(.., |v, _| cx.app.mixes.get(*v).is_err()) {
            cx.studio.map_list.forget(cx.gpu, &tracks::picture_of(gone));
            self.effects.remove(&gone);
        }
        let Ok(project) = cx.app.mixes.get(id).map(|m| m.project().clone()) else { return };
        let theirs = !project.tracks.is_empty() && ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
        let pencil = cx.app.mixes.get(id).is_ok_and(|m| m.look.pencil);
        if cx.focused && !pencil {
            self.keys(cx, id, &project, theirs);
        } else if cx.focused && pencil && !ui.io().want_text_input() && !ui.is_any_item_active() && !ui.io().key_ctrl() && !ui.io().key_super() {
            if pressed(ui, Key::D) {
                look(cx.app, id, |l| l.pencil = false);
            }
            if pressed(ui, Key::Space) && !kit_keys::steering() {
                play(cx, id);
            }
        }
        if project.tracks.is_empty() {
            Self::empty(cx, id);
        } else {
            let mut view = self.views.remove(&id).unwrap_or_default();
            let (free, zoom) = cx.app.mixes.get_mut(id).map(|m| (m.look.free, m.look.zoom_request.take())).unwrap_or_default();
            if let Some(zoom) = zoom {
                view.zoom(&project, cx.app.mix_head(id), Some(zoom));
            }
            let drawing = pencil.then_some(id);
            if self.pencil_open != drawing {
                self.pencil.reset();
                self.pencil_open = drawing;
            }
            let room = cx.room;
            let area = crate::ui::kit::layout::Area::here(ui, room);
            use crate::ui::kit::{layout::Len, tokens::size};
            let [transport, timeline] = area.rows(&[Len::Is(size::TOOL + 4.0), Len::REST], 0.0).try_into().unwrap();
            transport.draw(ui, |area| {
                cx.room = area.size();
                self.tools.transport(cx, id, &project, &mut view);
            });
            timeline.draw(ui, |area| {
                cx.room = area.size();
                if pencil {
                    self.pencil.draw(cx, id, &mut self.held);
                } else if let Some(menu) = view.draw(cx, id, &project, &mut self.held, free) {
                    self.menu = menu;
                }
            });
            cx.room = room;
            self.views.insert(id, view);
        }
        if let Some(_menu) = menu::popup(ui, MENU) {
            let (item, at) = self.menu;
            let point = if let Some(Item::Key(k)) = item { self.view(id).points.of(k) } else { None };
            self.tools.menu(cx, id, &project, item, point, tracks::frames(at, project.rate));
        }
        self.held.settle(ui);
        crate::ui::kit::touch::settle_cursor(ui);
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let Some(id) = front(app) else { return disc::panes(app) };
        let effects = Pane::new(EFFECTS, "Effects", Icon::Curve, Place::Foot).size_when_front(304.0);
        let takes = Pane::new(disc::TAKES, "Takes", Icon::Wave, Place::Foot).size_when_front(220.0);
        let properties = Pane::new(PROPERTIES, "Properties", Icon::Settings, Place::Right).size(272.0);
        match Self::page(app, id) {
            SoundPage::Edit if app.mixes.get(id).is_ok_and(|mix| mix.project().tracks.is_empty()) => vec![takes, effects, properties],
            SoundPage::Edit => vec![effects, takes, properties],
            SoundPage::Record => {
                let microphone = Pane::new(MICROPHONE, "Microphone", Icon::Mic, Place::Left).size(240.0);
                if app.mix_recorder(id).is_some_and(|r| r.is_taking()) {
                    vec![microphone]
                } else {
                    vec![microphone, Pane::new(CLEANUP, "Clean it up", Icon::Done, Place::Right).size(304.0), properties]
                }
            }
            SoundPage::Game => vec![
                Pane::new(game::KINDS, "What is it?", Icon::Sound, Place::Left).size(240.0),
                Pane::new(game::GAME, "In the game", Icon::Settings, Place::Right).size(304.0),
                takes, effects,
            ],
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        if let Some(mix) = front(app) {
            if id != disc::TAKES { return None; }
            let m = app.mixes.get(mix).ok()?;
            return Some(m.project().tracks.iter().map(|t| t.clips.len()).sum::<usize>().to_string());
        }
        self.disc.note(id)
    }

    fn pane(&mut self, pane: &str, cx: &mut Cx<'_, '_>) {
        let Page::Doc(Doc::Sound(id)) = cx.page else { return self.disc.pane(pane, cx) };
        match pane {
            disc::TAKES if Self::page(cx.app, id) == SoundPage::Game => self.game.takes(cx, id),
            disc::TAKES => wave::sources(cx, id),
            EFFECTS => self.effects.entry(id).or_default().draw(cx, id, &mut self.held),
            MICROPHONE => self.record.microphones(cx, id, &mut self.held),
            CLEANUP => self.record.properties(cx, id, &mut self.held),
            game::KINDS => self.game.kinds(cx, id, &mut self.held),
            game::GAME => self.game.properties(cx, id, &mut self.held),
            PROPERTIES => {
                let point = self.view(id).point();
                self.side.draw(cx, id, point, &mut self.held);
            }
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let Page::Doc(Doc::Sound(id)) = cx.page else { return self.disc.tools(cx) };
        let page = Self::page(cx.app, id);
        let (next, begin) = match page {
            SoundPage::Edit => {
                let Ok(project) = cx.app.mixes.get(id).map(|m| m.project().clone()) else { return };
                self.tools.draw(cx, id, &project, &mut self.held)
            }
            SoundPage::Record | SoundPage::Game => {
                use crate::ui::kit::bar;
                let taking = cx.app.mix_recorder(id).is_some_and(|r| r.is_taking());
                let next = tools::pages(cx.ui, page, taking);
                bar::gap(cx.ui);
                let begin = if page == SoundPage::Record {
                    self.record.tools(cx, id, &mut self.held);
                    false
                } else {
                    self.game.tools(cx, id, &mut self.held)
                };
                (if begin { Some(SoundPage::Record) } else { next }, begin)
            }
        };
        if let Some(next) = next {
            self.turn(cx, id, next, begin);
        }
    }

    fn status(&self, app: &App) -> Status {
        let Some(mix) = front(app).and_then(|id| app.mixes.get(id).ok()) else {
            let hint = match disc::front(app, app.front_page()).map(|k| k.group) {
                Some(crate::app::lsnd::LSND) => "Double click a piece to hear it. Ask for the other loop: it comes in when this take ends.",
                Some(crate::app::lsnd::SND) => "Drag to pick a stretch. Delete takes it out, S makes it silent.",
                Some(_) => "Click to play from a point. Drag to select a stretch. Space plays or stops it.",
                None => return Status::default(),
            };
            return Status { hint: hint.into(), cells: self.disc.cells(app) };
        };
        let rate = mix.rate();
        let pencil = mix.look.pencil.then(|| self.pencil.shown(app, mix.id)).flatten();
        let view = front(app).and_then(|id| self.views.get(&id));
        let point = view.and_then(|v| v.point()).and_then(|(whose, n)| whose.line(mix.project())?.points().get(n).copied());
        let recorder = app.mix_recorder(mix.id);
        let hint = match (&mix.stretch, mix.picked.len()) {
            _ if recorder.is_some_and(|r| r.is_taking()) => "Recording. Shift+R, Space or Escape ends the take.".to_owned(),
            _ if recorder.is_some() => "The microphone is on. Shift+R starts a take at the playhead, Escape turns it off.".to_owned(),
            _ if mix.look.page == SoundPage::Game => "Pick what it is and the rest is filled in. Then change what you like.".to_owned(),
            _ if mix.look.page == SoundPage::Record => "Drag across a take to use that part in Best parts.".to_owned(),
            _ if pencil.is_some() => "Drag over the dots to draw the sound by hand. Undo puts them back.".to_owned(),
            _ if point.is_some() => {
                let db = point.map_or(0.0, |p| p.db);
                let level = if db <= sound_edit::envelope::SILENT_DB { "silence".to_owned() } else { says_db(db) };
                format!("A volume point at {level}. Drag it, or press an arrow. Delete takes it away.")
            }
            _ if view.is_some_and(|v| v.has_points()) => "Volume points are picked. Drag them, or press an arrow. Delete takes them away.".to_owned(),
            _ if mix.reading() > 0 => "Reading the sound.".to_owned(),
            _ if mix.project().tracks.is_empty() => "Drop a WAV or FLAC anywhere on this page.".to_owned(),
            (Some(s), _) => {
                let tracks = if s.tracks.len() == 1 { "1 track".to_owned() } else { format!("{} tracks", s.tracks.len()) };
                format!("{} of {tracks}. Delete closes the gap, Shift+Delete leaves silence.", says_time(s.to - s.from, rate))
            }
            (None, 1) => "One clip is picked. A change is on it.".to_owned(),
            (None, n) if n > 1 => format!("{n} clips are picked. A change is on them."),
            _ => "Drag over a waveform to pick a stretch. A change with nothing picked is on all of it.".to_owned(),
        };
        if mix.project().tracks.iter().all(|t| t.clips.is_empty()) {
            let does = "Nothing is on its tracks. The game plays silence for it";
            return Status { hint, cells: vec![Cell { id: "sound-none", words: "No sound yet".into(), does, acts: false }] };
        }
        let mut cells = Vec::new();
        if let Some((samples, ms)) = pencil {
            cells.push(Cell { id: "sound-samples-shown", words: format!("{ms:.2} ms on show, {samples} samples"), does: "How many frames are in view", acts: false });
        }
        if mix.behind() > 0 {
            cells.push(Cell { id: "sound-behind", words: format!("{} to work out", mix.behind()), does: "Clips that are heard as they were until a change to them is worked out", acts: false });
        }
        cells.push(match mix.level() {
            Some(level) if level.over > 0 => Cell { id: "sound-loud", words: format!("Too loud: {} samples", level.over), does: "They are louder than a file can hold and would be cut off. Press to bring the whole sound down", acts: true },
            Some(level) if level.peak > 0.0 => Cell { id: "sound-peak", words: format!("Loudest {:.1} dB", 20.0 * level.peak.log10()), does: "How far the loudest point is under the most a file can hold", acts: false },
            _ => Cell { id: "sound-peak", words: "Loudest: none".into(), does: "How loud its loudest point is", acts: false },
        });
        cells.push(Cell { id: "sound-rate", words: format!("{} Hz", mix.output().rate), does: "The samples a second it is saved with", acts: false });
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "sound-loud"
            && let Some(mix) = front(cx.app)
        {
            chain::even(cx, mix);
        }
    }
}

/// What is picked, for what is off without it.
fn needs(some: bool) -> Option<&'static str> {
    (!some).then_some("Pick a stretch or a clip first")
}

/// What a change is on now, and whether there is any sound there.
fn on(app: &App, id: u64) -> Option<On> {
    app.mixes.get(id).ok().map(|m| m.on()).filter(|on| app.mixes.get(id).is_ok_and(|m| tracks::holds(m.project(), on)))
}

#[cfg(test)]
mod tests;
