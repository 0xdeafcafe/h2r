//! The pane at the right: what is picked, as fields. With nothing picked it
//! shows the cinematic itself.
//!
//! A number goes to the document as it is dragged and is one step of Undo
//! when it is let go of (`Cinematic::settle`). Words go once they are
//! typed.

use std::collections::BTreeSet;

use ::workspace::cinematic::key_curves::mouth::Shape;
use ::workspace::cinematic::timeline::{
    Actor, Body, Camera, Clip, Colour, Effect, Event, Face, Fade, Kind, Light, Line, Look, Prop, Sound, SoundSource, Spot, Stand, Timeline, TitleCard, Weapon, What, mouth_prop,
};
use ::workspace::cinematic::{Change, Cinematic as Document, Ease, Keyed, Player, Ripple, Start, Watcher, Watching};
use dear_imgui_rs::Ui;

use super::menus::{EASES, STYLES};
use super::{act, change, drag, drops, menus, own, secs, stage, ticks, tools};
use crate::app::cinematics::acts::{self, Come, Hand, Moves};
use crate::app::cinematics::authored::{Edit, Pick};
use crate::app::cinematics::line;
use crate::app::cinematics::mouth;
use crate::app::cinematics::set_piece::edit::CutStyle;
use crate::app::cinematics::sheet::{PROPS, clip_name, leaf, seconds};
use crate::app::cinematics::timeline::Target;
use crate::app::cinematics::words::sentence;
use crate::app::{Action, App, CinematicAction, tag_api};
use crate::ui::kit::button::{self, Button};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{self, Change as Mark, Combo, Number, Shown, TagField, TagHit, TextField, Vector};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::{self, Draft as NameDraft};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::screens::world::land::{self, Draft};
use crate::ui::shell::Cx;

/// How high the shot's picture is.
const PICTURE: f32 = size::LEVEL_PICTURE;
/// How far a camera looks up at somebody it is told to look at: their head.
const HEAD: f64 = 0.6;

/// The words of a document that are typed in a field, and whose they are.
#[derive(Clone, Debug, PartialEq)]
enum Words {
    Title,
    Clip(u64),
    Subtitle(u64),
    Card(u64),
    Call(u64),
    Marker(u64),
    Expression(u64),
    Track(u64),
    Actor(String),
}

/// Words on their way to a document, by its script's name.
#[derive(Clone, Debug, PartialEq)]
struct Typed {
    of: String,
    whose: Words,
    words: String,
    /// Its field was drawn this frame.
    seen: bool,
}

/// What a person's model can play: the graph, and each animation with how
/// many ticks it is.
type Plays = Result<(String, Vec<(String, u32)>), String>;

#[derive(Default)]
pub(super) struct Side {
    /// The bands that are folded.
    shut: BTreeSet<&'static str>,
    typed: Option<Typed>,
    name: Option<NameDraft<(String, Words, String)>>,
    ask_name: bool,
    /// How long a shot of the level's own is to be.
    lasts: Draft<f32>,
    /// How long its camera takes to go over to it.
    over: Draft<f32>,
    /// The animations last asked for, and of what.
    plays: Option<(String, Plays)>,
}

/// What of a document the fields show.
struct Of<'a> {
    doc: &'a Document,
    line: &'a Timeline,
    /// The same as the package holds it.
    kept: Option<(&'a Document, &'a Timeline)>,
}

impl<'a> Of<'a> {
    /// `clip` as the package holds it, where it holds one.
    fn was(&self, clip: &Clip) -> Option<&'a Clip> {
        self.kept?.1.main.clip(clip.id).ok()
    }
}

/// What a value was when it was saved, where it is another now, and whether
/// its mark was pressed to put that back.
#[derive(Default)]
struct Was {
    words: Option<String>,
    back: bool,
}

impl Was {
    /// `was` in words, unless that is what the row says `now`.
    fn of(was: Option<String>, now: &str) -> Self {
        Self { words: was.filter(|was| was != now), back: false }
    }

    fn row(&mut self, ui: &Ui, id: &str, tip: Tip<'_>, field: impl FnOnce(f32)) {
        self.back |= land::property(ui, id, tip, self.words.as_deref(), field);
    }
}

/// The edit that puts `words` where `whose` says, or none for a name that
/// is left empty or that is gone.
fn wrote(doc: &Document, line: &Timeline, whose: &Words, words: &str) -> Option<Edit> {
    let words = words.trim();
    let what = |id: u64| line.main.clip(id).ok().map(|c| c.what.clone());
    let named = !words.is_empty();
    let change = match whose {
        Words::Title => return (named && words != doc.title).then(|| Edit::About { title: Some(words.to_owned()), start: None, watching: None }),
        Words::Clip(id) => acts::called(line.main.clip(*id).ok().filter(|_| named)?.id, words),
        Words::Track(id) => {
            line.main.track(*id).ok().filter(|_| named)?;
            Change::SetTrack { track: *id, name: Some(words.to_owned()), mute: None, solo: None, lock: None }
        }
        Words::Actor(name) => {
            let to = Actor { name: words.to_owned(), ..line.actor(name).filter(|_| named)?.clone() };
            Change::SetActor { actor: name.clone(), to }
        }
        Words::Subtitle(id) => match what(*id)? {
            What::Dialogue(l) => acts::with(*id, What::Dialogue(Line { subtitle: words.to_owned(), ..l })),
            _ => return None,
        },
        Words::Card(id) => match what(*id)? {
            What::Title(t) => acts::with(*id, What::Title(TitleCard { text: words.to_owned(), ..t })),
            _ => return None,
        },
        Words::Call(id) => match what(*id)? {
            What::Event(_) if named => acts::with(*id, What::Event(Event { call: words.to_owned() })),
            _ => return None,
        },
        Words::Expression(id) => match what(*id)? {
            What::Face(f) => acts::with(*id, What::Face(Face { expression: named.then(|| words.to_owned()), ..f })),
            _ => return None,
        },
        Words::Marker(id) => {
            let on = |spot: &mut Spot| {
                if let Spot::Actor { marker, .. } = spot {
                    *marker = words.to_owned();
                }
            };
            match what(*id)? {
                What::Light(mut l) => {
                    on(&mut l.spot);
                    acts::with(*id, What::Light(l))
                }
                What::Effect(mut e) => {
                    on(&mut e.spot);
                    acts::with(*id, What::Effect(e))
                }
                _ => return None,
            }
        }
    };
    Some(Edit::Line(vec![change]))
}

/// The tick of `clip` the fields show and change: the playhead's while it
/// is inside, and else where the clip has come in.
fn inside(clip: &Clip, head: u32) -> u32 {
    if clip.at <= head && head < clip.end() { head } else { clip.at + clip.fade_in.ticks.min(clip.len.saturating_sub(1)) }
}

/// `face` with as much of `shape` as `value` says, where nothing says how
/// much there is yet.
fn shaped(face: &Face, shape: Shape, value: f64) -> Option<Face> {
    let mut mouth = face.mouth.clone().unwrap_or_default();
    mouth.set(shape, Keyed::Fixed(value)).ok()?;
    Some(Face { mouth: Some(mouth), ..face.clone() })
}

/// Why nobody's mouth can be shaped by what is said in `clip`, a line, or
/// under it, a face.
fn mute(line: &Timeline, clip: &Clip) -> Option<&'static str> {
    match &clip.what {
        What::Dialogue(_) => mouth::speaker(line, clip).is_none().then_some("Pick who says it first"),
        _ => {
            let track = line.main.track_of(clip.id).ok()?;
            let actor = line.main.actor_of(track.id)?;
            mouth::says(line, actor, clip.at, clip.end()).is_empty().then_some("They say nothing while its bar lasts. Put a line of theirs under it")
        }
    }
}

/// Which of two mouths has the say, for a line with a Face clip over it and
/// for the Face clip. None where there is only the one.
fn who_says(doc: &Document, line: &Timeline, clip: &Clip) -> Option<String> {
    let says = Player::new(doc).ok()?.says();
    let mine: Vec<_> = says.iter().filter(|s| s.line == clip.id || s.faces.contains(&clip.id)).collect();
    let first = mine.first()?;
    let Some(by_face) = mine.iter().find(|s| s.face()) else {
        return Some("The sound's own mouth has the say: the Face clip moves nothing, as the Body track has no animation under it".into());
    };
    if first.line != clip.id {
        return Some("This has the say over the lines under it: the mouth their sound has is left out".into());
    }
    let face = by_face.faces.first().and_then(|id| line.main.clip(*id).ok()).map(clip_name);
    let name = face.map_or(String::new(), |n| format!(" {n:?}"));
    let rest = match by_face.shut {
        0 => String::new(),
        shut => format!(". It leaves the mouth shut for {} of the line", seconds(shut)),
    };
    Some(format!("The Face clip{name} has the say: the mouth the sound has is left out{rest}"))
}

/// A value of the document in the unit its field has, and back.
fn unit(prop: &str) -> (f64, &'static str, f32, usize) {
    match prop {
        "roll" | "yaw" | "turn" | "shake_turn" => (180.0 / std::f64::consts::PI, "\u{b0}", 0.5, 1),
        "along" | "focus_blur" | "amount" => (100.0, "%", 0.5, 0),
        shape if shape.starts_with("mouth_") => (100.0, "%", 0.5, 0),
        "volume_db" => (1.0, "dB", 0.1, 1),
        "fov" => (1.0, "\u{b0}", 0.25, 0),
        "hour" => (1.0, "h", 0.02, 1),
        "focus_distance" | "reach" | "shake_shift" => (1.0, "units", 0.02, 2),
        _ => (1.0, "", 0.02, 2),
    }
}

/// The least and the most a field of `prop` takes, in its own unit.
fn ends(prop: &str) -> Option<[f32; 2]> {
    Some(match prop {
        "along" | "focus_blur" | "amount" => [0.0, 100.0],
        shape if shape.starts_with("mouth_") => [0.0, 100.0],
        "volume_db" => [-60.0, 12.0],
        "fov" => tools::LENS,
        "hour" => [0.0, 24.0],
        "focus_distance" | "reach" | "brightness" | "shake_shift" => [0.0, 1000.0],
        _ => return None,
    })
}

fn about(prop: &str) -> &'static str {
    match prop {
        "position" => "Where it is in the level",
        "turn" => "Which way it is turned: round, up or down, and over to a side",
        "roll" => "How far the camera leans to a side",
        "look_at" => "The place the camera is turned to",
        "along" => "How far along its path it is",
        "focus_distance" => "How far off things are sharp",
        "focus_blur" => "How soft everything else is",
        "yaw" => "Which way they are turned",
        "mouth_open" => "The jaw all the way down, as in \"car\"",
        "mouth_wide" => "The corners out, as in \"see\"",
        "mouth_round" => "The lips forward, as in \"you\"",
        "mouth_teeth" => "The lower lip under the teeth, as in \"five\"",
        "mouth_closed" => "The lips pressed together, as in \"map\"",
        "fov" => "How wide the camera sees",
        "shake_shift" => "How far the camera is thrown about",
        "shake_turn" => "How far the camera is turned about",
        "volume_db" => "Louder or softer than the sound was made",
        "colour" => "The colour of its light",
        "brightness" => "How strong its light is",
        "reach" => "How far its light goes",
        "amount" => "How much of the picture it covers",
        "hour" => "Where the sun is",
        _ => "What it is at the playhead",
    }
}

/// A row with a number. The number it was changed to.
fn number(ui: &Ui, id: &str, tip: Tip<'_>, value: f32, look: impl FnOnce(Number<'_>) -> Number<'_>) -> Option<f32> {
    number_was(ui, id, tip, value, &mut Was::default(), look)
}

/// The same with the mark of one that is not as it was saved.
fn number_was(ui: &Ui, id: &str, tip: Tip<'_>, value: f32, was: &mut Was, look: impl FnOnce(Number<'_>) -> Number<'_>) -> Option<f32> {
    let mut shown = value;
    let mut changed = false;
    was.row(ui, id, tip, |w| changed = look(Number::new(id, tip, w)).show(ui, &mut shown));
    (changed && shown.is_finite()).then_some(shown)
}

/// A row with a number to an axis. What they were changed to, and whether
/// the 3D view was asked to take over.
fn vector(ui: &Ui, id: &str, tip: Tip<'_>, value: [f32; 3], unit: &str, steers: bool, off: Option<&str>) -> (Option<[f32; 3]>, bool) {
    vector_was(ui, id, tip, value, unit, steers, off, &mut Was::default())
}

/// The same with the mark of one that is not as it was saved.
#[allow(clippy::too_many_arguments)]
fn vector_was(ui: &Ui, id: &str, tip: Tip<'_>, value: [f32; 3], unit: &str, steers: bool, off: Option<&str>, was: &mut Was) -> (Option<[f32; 3]>, bool) {
    let mut shown = value;
    let mut hit = field::VectorHit::default();
    let (speed, decimals) = if unit.is_empty() { (0.02, 2) } else { (0.5, 1) };
    was.row(ui, id, tip, |width| hit = Vector { id, tip, width, speed, decimals, unit, steers, change: Mark::None, off }.show(ui, &mut shown));
    ((hit.changed && shown.iter().all(|v| v.is_finite())).then_some(shown), hit.steer)
}

/// A row that says something and takes no change, with why.
fn said(ui: &Ui, id: &str, tip: Tip<'_>, words: &str, off: Option<&str>) {
    land::property(ui, id, tip, None, |w| {
        Shown { off, ..Shown::new(id, tip, words, w) }.show(ui);
    });
}

/// A row that picks one of `words`. `now` is what is in effect in words,
/// for one that is none of them.
fn pick(ui: &Ui, id: &str, tip: Tip<'_>, words: &[&str], on: Option<usize>, now: &str, off: Option<&str>) -> Option<usize> {
    pick_was(ui, id, tip, words, on, now, off, None, &mut Was::default())
}

/// The same with an icon, and with the mark of one that is not as it was
/// saved.
#[allow(clippy::too_many_arguments)]
fn pick_was(ui: &Ui, id: &str, tip: Tip<'_>, words: &[&str], on: Option<usize>, now: &str, off: Option<&str>, icon: Option<Icon>, was: &mut Was) -> Option<usize> {
    let shown = on.and_then(|n| words.get(n)).copied().unwrap_or(now);
    let mut picked = None;
    was.row(ui, id, tip, |w| {
        let combo = Combo::new(id, tip, shown, w).off(off);
        let combo = if let Some(icon) = icon { combo.icon(icon) } else { combo };
        picked = combo.choose(ui, words, on.unwrap_or(words.len()));
    });
    picked.filter(|n| Some(*n) != on)
}

/// A row with a tick, and `words` beside it. Whether it was changed.
fn check(ui: &Ui, id: &str, tip: Tip<'_>, words: &str, on: &mut bool, off: Option<&str>) -> bool {
    let mut hit = false;
    land::property(ui, id, tip, None, |_| hit = button::check(ui, id, &Tip { name: words, ..tip }, on, false, off));
    hit
}

/// A row with a tag. The path it now has, "" for none.
fn tag(cx: &mut Cx<'_, '_>, id: &str, tip: Tip<'_>, icon: Icon, path: &str, takes: &[&str]) -> Option<String> {
    let ui = cx.ui;
    let class = takes.first().copied().unwrap_or_default();
    let mut classed = takes.iter().map(|class| format!("{class}:{path}"));
    let found = classed.find_map(|text| tag_api::find_tag(cx.app.shown_tags(), &text));
    let mut hit = None;
    let tip = tip.note("Drag another onto it from the Library");
    land::property(ui, id, tip, None, |width| {
        hit = TagField { id, tip, icon, path, class, missing: found.is_none() && !path.is_empty(), takes, width, change: Mark::None, off: None }.show(ui);
    });
    match hit? {
        TagHit::Pick => {
            cx.show_pane("library");
            None
        }
        TagHit::Open => {
            cx.actions.extend(found.map(Action::OpenTagBeside));
            None
        }
        TagHit::Clear => Some(String::new()),
        TagHit::Drop(path) => Some(path),
    }
}

/// Push what an ask answered, or say why it could not be.
fn put(cx: &mut Cx<'_, '_>, asked: Result<Change, String>) {
    match asked {
        Ok(one) => cx.actions.push(change(vec![one])),
        Err(why) => cx.app.info(sentence(&why)),
    }
}

pub(super) fn available_actor(line: &Timeline, own: &str, name: &str) -> Result<(), String> {
    rename::unique(name, line.cast.iter().filter(|actor| actor.name != own).map(|actor| actor.name.as_str()))
}

impl Side {
    pub(super) fn rename(&mut self, cx: &mut Cx<'_, '_>) {
        if own(cx.app).is_none() {
            return;
        }
        let band = match cx.app.cinematics.authored.picked {
            Some(Pick::Track(_)) => "cine-track",
            Some(Pick::Clip(_)) => "cine-clip",
            None => "cine-whole",
            _ => return,
        };
        self.shut.remove(band);
        if band == "cine-track" {
            self.shut.remove("cine-actor");
        } else if band == "cine-clip" {
            self.shut.remove("cine-shot");
        }
        self.ask_name = true;
        cx.show_pane(super::PROPERTIES);
        crate::perf::keep_drawing("cinematic Properties rename");
    }

    fn name(&mut self, cx: &mut Cx<'_, '_>, id: &str, tip: Tip<'_>, hint: &str, of: &Of<'_>, whose: Words, now: &str) {
        let ui = cx.ui;
        let target = (of.doc.script.clone(), whose.clone(), now.to_owned());
        if self.name.as_ref().is_none_or(|draft| draft.of != target) {
            self.name = Some(NameDraft::new(target, now).unfocused());
        }
        let draft = self.name.as_mut().expect("cinematic name draft");
        if std::mem::take(&mut self.ask_name) {
            draft.focus();
        }
        let mut finished = false;
        let title = whose == Words::Title;
        let saved = if let Words::Clip(clip) = whose { of.kept.and_then(|(_, line)| line.main.clip(clip).ok()) } else { None };
        let saved = saved.map(|clip| clip.name.as_str()).filter(|was| !was.trim().is_empty() && *was != now);
        let change = if saved.is_some() { Mark::Everywhere } else { Mark::None };
        let hit = Property { id, tip, fixed: title, change, was: saved.unwrap_or_default(), value: now, ..Property::default() }.show(ui, |w, label| {
            let field = TextField::new(id, tip, hint, w);
            finished = draft.show_checked(ui, field, |name| {
                if let Words::Actor(actor) = &whose {
                    available_actor(of.line, actor, name)?;
                }
                let edit = wrote(of.doc, of.line, &whose, name).ok_or("This item is no longer available to rename")?;
                cx.app.cinematic_author(Some(&of.doc.script), edit).map(drop).map_err(|why| why.message().to_owned())
            }).is_some();
            if !finished && rename::focused(ui) {
                draft.focus();
            }
            if title && let Some(_menu) = menu::context(ui, "cine-title", label) {
                let off = (!cx.app.cinematics.authored.unsaved(of.doc)).then_some("There is nothing to save");
                if MenuRow::new("cine-save", "Save it").does("Writes it to the package").icon(Icon::Save).key(Bound::Own("Cmd+S")).off(off).show(ui) {
                    cx.actions.push(act(CinematicAction::Save(None)));
                }
            }
        });
        if hit.reset
            && let Some(edit) = saved.and_then(|was| wrote(of.doc, of.line, &whose, was))
        {
            finished = true;
            cx.actions.push(act(CinematicAction::Author { name: None, edit }));
        }
        if finished {
            self.name = None;
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let room = cx.room;
        let mine = own(cx.app).map(|(doc, line)| (doc.clone(), line));
        // One that no package holds yet has nothing to go back to.
        let saved = mine.as_ref().and_then(|(doc, _)| cx.app.cinematics.authored.saved.get(&doc.script.to_ascii_lowercase()));
        let saved = saved.map(|doc| (doc.clone(), doc.to_timeline()));
        let kept = saved.as_ref().map(|(doc, line)| (doc, line));
        scroll(ui, "##cine-side", room, || match &mine {
            Some((doc, line)) => self.mine(cx, &Of { doc, line, kept }),
            None if cx.app.cinematics.row().is_some() => self.scripted(cx),
            None => land::say(ui, Level::Info, "Pick a cinematic at the left, or make one"),
        });
        let held = ui.is_any_item_active();
        if let Some(t) = self.typed.take_if(|t| !(t.seen && held)) {
            let edit = cx.app.cinematics.authored.doc(&t.of).and_then(|doc| wrote(doc, &doc.to_timeline(), &t.whose, &t.words));
            cx.actions.extend(edit.map(|edit| act(CinematicAction::Author { name: Some(t.of), edit })));
        }
        if let Some(t) = &mut self.typed {
            t.seen = false;
        }
    }

    /// A band's head. Whether it is open.
    fn band(&mut self, ui: &Ui, id: &'static str, words: &str) -> bool {
        let mut open = !self.shut.contains(id);
        form::band(ui, id, words, "", &mut open);
        if open {
            self.shut.remove(id);
        } else {
            self.shut.insert(id);
        }
        open
    }

    /// A row that is typed in.
    fn text(&mut self, ui: &Ui, id: &str, tip: Tip<'_>, hint: &str, of: &Document, whose: Words, now: &str) {
        let held = self.typed.as_mut().filter(|t| t.whose == whose && t.of == of.script);
        let mut words = match held {
            Some(t) => {
                t.seen = true;
                t.words.clone()
            }
            None => now.to_owned(),
        };
        let mut changed = false;
        land::property(ui, id, tip, None, |w| changed = TextField::new(id, tip, hint, w).show(ui, &mut words));
        if changed {
            self.typed = Some(Typed { of: of.script.clone(), whose, words, seen: true });
        }
    }

    /// A cinematic of the package.
    fn mine(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>) {
        let head = cx.app.cinematics.shown_tick();
        let picked = cx.app.cinematics.authored.picked;
        let clip = |id: u64| of.line.main.clip(id).ok();
        match picked {
            Some(Pick::Clip(id)) if clip(id).is_some() => {
                let Some(clip) = clip(id) else { return };
                if clip.what.kind() == Kind::Camera {
                    self.shot(cx, of, clip);
                    self.camera(cx, of, clip, inside(clip, head));
                    self.watching(cx, of);
                } else {
                    self.clip(cx, of, clip, inside(clip, head));
                }
            }
            Some(Pick::Track(id)) if of.line.main.track(id).is_ok() => match of.line.main.actor_of(id).and_then(|a| of.line.actor(a)) {
                Some(actor) => self.actor(cx, of, actor),
                None => self.track(cx, of, id),
            },
            Some(Pick::Point(i)) if of.doc.points.get(i).is_some() => self.point(cx, of, i),
            Some(Pick::Flag(i)) if of.doc.flags.get(i).is_some() => self.flag(cx, of, i),
            _ => {
                self.whole(cx, of);
                self.watching(cx, of);
                self.comes(cx, of);
            }
        }
    }

    fn whole(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>) {
        let ui = cx.ui;
        if !self.band(ui, "cine-whole", "The cinematic") {
            return;
        }
        self.name(cx, "cine-title", Tip::new("Name", "What it is called here"), "Its name", of, Words::Title, &of.doc.title);
        said(ui, "cine-in", Tip::new("In", "The level it plays in"), leaf(&of.doc.map), None);
        // What starts it.
        let others: Vec<String> = match &cx.app.cinematics.rows {
            Some(Ok(rows)) => rows.iter().map(|r| r.name.clone()).filter(|n| !n.eq_ignore_ascii_case(&of.doc.script)).collect(),
            _ => Vec::new(),
        };
        let mut words = vec!["When a script says", "As the level starts"];
        if !others.is_empty() || matches!(of.doc.start, Start::Script { .. }) {
            words.push("After a script");
        }
        let on = match &of.doc.start {
            Start::Event => 0,
            Start::Level => 1,
            Start::Script { .. } => 2,
        };
        let mut start = None;
        let starts = |start: &Start| match start {
            Start::Event => "When a script says".to_owned(),
            Start::Level => "As the level starts".to_owned(),
            Start::Script { script } => format!("After {script}"),
        };
        let mut was = Was::of(of.kept.map(|(doc, _)| starts(&doc.start)), &starts(&of.doc.start));
        if let Some(n) = pick_was(ui, "cine-start", Tip::new("Plays", "What starts it in the game"), &words, Some(on), "", None, None, &mut was) {
            start = match n {
                0 => Some(Start::Event),
                1 => Some(Start::Level),
                _ => others.first().map(|script| Start::Script { script: script.clone() }),
            };
        }
        if let Start::Script { script } = &of.doc.start {
            let names: Vec<&str> = others.iter().map(String::as_str).collect();
            let at = others.iter().position(|n| n.eq_ignore_ascii_case(script));
            if let Some(n) = pick(ui, "cine-start-script", Tip::new("After", "It plays when this script has ended"), &names, at, script, None) {
                start = others.get(n).map(|script| Start::Script { script: script.clone() });
            }
        }
        if was.back {
            start = of.kept.map(|(doc, _)| doc.start.clone());
        }
        if let Some(start) = start {
            cx.actions.push(act(CinematicAction::Author { name: None, edit: Edit::About { title: None, start: Some(start), watching: None } }));
        }
        let only = Some("A cinematic always ends with the player where they were");
        pick(ui, "cine-then", Tip::new("Then", "What comes after it"), &["Back to the player"], Some(0), "", only);
        let length = of.line.main.ticks();
        if length > 0 {
            said(ui, "cine-lasts", Tip::new("Lasts", "From its start to the end of its last bar"), &seconds(length), None);
        }
    }

    /// The player and the screen while it plays.
    fn watching(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>) {
        const WAYS: [Watcher; 3] = [Watcher::Hidden, Watcher::Still, Watcher::Free];
        let ui = cx.ui;
        if !self.band(ui, "cine-watching", "While it plays") {
            return;
        }
        let now = of.doc.watching;
        let mut to = now;
        let words = ["Hidden, cannot move", "Seen, cannot move", "As free as the level has them"];
        let on = WAYS.iter().position(|w| *w == now.player);
        let kept = of.kept.map(|(doc, _)| doc.watching);
        let word = |way: Watcher| WAYS.iter().position(|w| *w == way).map_or("", |n| words[n]);
        let mut was = Was::of(kept.map(|w| word(w.player).to_owned()), word(now.player));
        if let Some(n) = pick_was(ui, "cine-player", Tip::new("Player", "What the player is meanwhile"), &words, on, "", None, None, &mut was) {
            to.player = WAYS[n];
        }
        if let (true, Some(kept)) = (was.back, kept) {
            to.player = kept.player;
        }
        let mut skips = true;
        let always = "Any button skips a cinematic in the game, and it has no switch for it";
        check(ui, "cine-skips", Tip::new("Skips", "The player can end it early"), "with any button", &mut skips, Some(always));
        let tip = Tip::new("Black bars", "Black above and below, as in a cinema");
        let bars = |on: bool| if on { "on" } else { "off" }.to_owned();
        let was = Was::of(kept.map(|w| bars(w.bars)), &bars(now.bars)).words;
        let mark = if was.is_some() { Mark::Everywhere } else { Mark::None };
        let row = Property { id: "cine-bars", tip, change: mark, was: was.as_deref().unwrap_or_default(), ..Property::default() };
        let hit = row.show(ui, |_, _| _ = button::tick(ui, "cine-bars", &tip, &mut to.bars, None));
        // Its name and its mark both turn it over: there are two ways to be.
        if hit.selected || hit.edit || hit.reset {
            to.bars = !now.bars;
        }
        if to != now {
            let watching: Watching = to;
            cx.actions.push(act(CinematicAction::Author { name: None, edit: Edit::About { title: None, start: None, watching: Some(watching) } }));
        }
    }

    /// How the whole comes in and goes out.
    fn comes(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>) {
        let ui = cx.ui;
        if !self.band(ui, "cine-ends", "Comes in and out") {
            return;
        }
        let now = acts::whole(of.line);
        let longest = secs(of.line.main.ticks());
        let off = (longest <= 0.0).then_some("There is nothing in it yet");
        for (end, id, name, does) in [(0, "cine-fades-in", "Fades in", "How long the picture takes to come out of black"), (1, "cine-fades-out", "Fades out", "How long it takes to go to black at the end")] {
            let kept = of.kept.map(|(_, line)| acts::whole(line)[end]);
            let mut was = Was::of(kept.map(seconds), &seconds(now[end]));
            if let Some(v) = number_was(ui, id, Tip::new(name, does), secs(now[end]), &mut was, |n| n.ends([0.0, longest.min(10.0)]).step(0.02, 1).unit("s").off(off)) {
                cx.actions.push(drag(acts::set_whole(of.line, end, ticks(v))));
            }
            if let (true, Some(kept)) = (was.back, kept) {
                cx.actions.push(change(acts::set_whole(of.line, end, kept)));
            }
        }
    }

    /// A shot: what it is called, how it comes in and where it goes.
    fn shot(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, clip: &Clip) {
        let What::Camera(camera) = &clip.what else { return };
        let ui = cx.ui;
        if !self.band(ui, "cine-shot", "Shot") {
            return;
        }
        picture(cx, inside(clip, cx.app.cinematics.shown_tick()));
        self.name(cx, "cine-shot-name", Tip::new("Name", "What the shot is called"), "Its name", of, Words::Clip(clip.id), &clip.name);
        let now = acts::comes(of.line, clip);
        let on = Come::ALL.iter().position(|c| *c == now);
        let tip = Tip::new("Comes in", "How the picture goes from the shot before to this one");
        let saved = of.was(clip);
        let way = of.kept.and_then(|(_, line)| Some(acts::comes(line, saved?)));
        let word = |way: Come| Come::ALL.iter().position(|c| *c == way).map_or("", |n| Come::WORDS[n]);
        let mut was = Was::of(way.map(|way| word(way).to_owned()), word(now));
        if let Some(n) = pick_was(ui, "cine-shot-in", tip, &Come::WORDS, on, "", None, None, &mut was) {
            cx.actions.push(change(acts::come(of.line, clip, Come::ALL[n], acts::SOON)));
        }
        if let (true, Some(way), Some(saved)) = (was.back, way, saved) {
            let over = if saved.fade_in.ticks > 0 { saved.fade_in.ticks } else { acts::SOON };
            cx.actions.push(change(acts::come(of.line, clip, way, over)));
        }
        if now == Come::Moves {
            let tip = Tip::new("Over", "How long the camera takes to come over");
            if let Some(v) = number(ui, "cine-shot-over", tip, secs(clip.fade_in.ticks), |n| n.ends([0.1, secs(clip.len).max(0.1)]).step(0.02, 1).unit("s")) {
                cx.actions.push(drag(acts::come(of.line, clip, Come::Moves, ticks(v).max(1))));
            }
        }
        lasts(cx, clip, saved);
        // Where it goes, and how it sets off.
        let moves = acts::moves(of.doc, camera);
        let mut words = vec!["Stands still".to_owned()];
        words.extend(of.doc.points.iter().map(|p| format!("Travels to {}", p.name)));
        let refs: Vec<&str> = words.iter().map(String::as_str).collect();
        let on = match &moves {
            Moves::Still => Some(0),
            Moves::To(name) => of.doc.points.iter().position(|p| p.name.eq_ignore_ascii_case(name)).map(|n| n + 1),
            _ => None,
        };
        let other = goes(&moves);
        let was_camera = saved.and_then(camera_in);
        let kept = of.kept.and_then(|(doc, _)| Some(goes(&acts::moves(doc, was_camera?))));
        let mut was = Was::of(kept, &other);
        let tip = Tip::new("Moves", "Where the camera goes while the shot lasts");
        if let Some(n) = pick_was(ui, "cine-shot-moves", tip, &refs, on, &other, None, Some(Icon::Path), &mut was) {
            let to = n.checked_sub(1).and_then(|i| of.doc.points.get(i)).map(|p| p.name.as_str());
            put(cx, acts::go(of.doc, clip, to));
        }
        if was.back {
            cx.actions.extend(stands_back(clip, camera, was_camera));
        }
        let ease = acts::ease(camera);
        eases(cx, "cine-shot-ease", clip, ease, was_camera.map(acts::ease));
    }

    /// A shot's camera at `tick`.
    fn camera(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, clip: &Clip, tick: u32) {
        let What::Camera(camera) = &clip.what else { return };
        let ui = cx.ui;
        if !self.band(ui, "cine-camera", "Camera") {
            return;
        }
        let was_camera = of.was(clip).and_then(camera_in);
        let eye = stage::eye(cx.app, tick);
        let off = match acts::hand(of.doc, of.line, tick) {
            Hand::Off(why) => Some(why),
            Hand::Point(_) | Hand::Clip(_) => None,
        };
        if let Some(eye) = eye {
            let on_point = match &camera.stand {
                Stand::Point { point } => format!("On the camera point {point}: every shot from it goes along"),
                _ => String::new(),
            };
            let tip = Tip::new("Stands at", "Where the camera is").note(&on_point);
            // The same moment of the shot as it was saved.
            let saved = of.kept.zip(of.was(clip)).and_then(|((doc, _), was)| {
                let into = tick.saturating_sub(clip.at).min(was.len.saturating_sub(1));
                stage::eye_in(doc, was.at + into)
            });
            let three = |v: [f32; 3], decimals: usize| v.map(|v| format!("{v:.decimals$}")).join(", ");
            let turned = |turn: [f32; 3]| three(turn.map(f32::to_degrees), 1);
            let mut at_was = Was::of(saved.map(|e| three(e.at, 2)), &three(eye.at, 2));
            let (at, steer) = vector_was(ui, "cine-camera-at", tip, eye.at, "", true, off, &mut at_was);
            let looks = camera.look.is_some().then_some("It is turned to what it looks at");
            let tip = Tip::new("Turned", "Round, up or down, and over to a side").note(&on_point);
            let mut turn_was = Was::of(saved.map(|e| turned(e.turn)), &turned(eye.turn));
            let (turn, _) = vector_was(ui, "cine-camera-turn", tip, eye.turn.map(f32::to_degrees), "\u{b0}", false, off.or(looks), &mut turn_was);
            if let (true, Some(saved)) = (at_was.back || turn_was.back, saved) {
                let at = if at_was.back { saved.at } else { eye.at };
                let turn = if turn_was.back { saved.turn } else { eye.turn };
                let edit = acts::moved(of.doc, of.line, tick, at, turn);
                cx.actions.extend(edit.map(|edit| act(CinematicAction::Author { name: None, edit })));
            }
            if at.is_some() || turn.is_some() {
                let turn = turn.map_or(eye.turn, |t| t.map(f32::to_radians));
                let edit = acts::moved(of.doc, of.line, tick, at.unwrap_or(eye.at), turn);
                cx.actions.extend(edit.map(|edit| act(CinematicAction::AuthorDrag(edit))));
            }
            if steer {
                cx.actions.extend([act(CinematicAction::See(crate::app::cinematics::See::Shot)), act(CinematicAction::Steer(true))]);
            }
            let tip = Tip::new("Lens", "How wide the camera sees. Where the shot has keys for it, this puts one at the playhead");
            let degrees = |v: f32| format!("{v:.0}\u{b0}");
            let mut was = Was::of(saved.map(|e| degrees(e.lens)), &degrees(eye.lens));
            if let Some(v) = number_was(ui, "cine-camera-lens", tip, eye.lens, &mut was, |n| n.ends(tools::LENS).step(0.25, 0).unit("\u{b0}")) {
                cx.actions.extend(acts::lens(clip, tick, f64::from(v)).map(|c| drag(vec![c])));
            }
            if let (true, Some(kept)) = (was.back, was_camera) {
                cx.actions.push(change(vec![acts::with(clip.id, What::Camera(Camera { fov: kept.fov.clone(), ..camera.clone() }))]));
            }
        }
        // What it is turned to.
        let mut words = vec!["none"];
        words.extend(of.line.cast.iter().map(|a| a.name.as_str()));
        words.extend(of.doc.flags.iter().map(|f| f.name.as_str()));
        let people = of.line.cast.len();
        let (on, other) = match &camera.look {
            None => (Some(0), String::new()),
            Some(Look::Actor { actor, .. }) => (of.line.cast.iter().position(|a| a.name.eq_ignore_ascii_case(actor)).map(|n| n + 1), actor.clone()),
            Some(Look::Flag { flag }) => (of.doc.flags.iter().position(|f| f.name.eq_ignore_ascii_case(flag)).map(|n| n + 1 + people), flag.clone()),
            Some(Look::Place { .. }) => (None, "A place in the level".to_owned()),
        };
        let recorded = matches!(camera.stand, Stand::Recorded { .. }).then_some("This camera is a recording: it is as it was made");
        let named = |look: &Option<Look>| match look {
            None => "none".to_owned(),
            Some(Look::Actor { actor, .. }) => actor.clone(),
            Some(Look::Flag { flag }) => flag.clone(),
            Some(Look::Place { .. }) => "A place in the level".to_owned(),
        };
        let mut was = Was::of(was_camera.map(|c| named(&c.look)), &named(&camera.look));
        let tip = Tip::new("Looks at", "Keeps somebody, or a mark, in the middle");
        if let Some(n) = pick_was(ui, "cine-camera-look", tip, &words, on, &other, recorded, Some(Icon::Target), &mut was) {
            let look = match n {
                0 => None,
                n if n <= people => Some(Look::Actor { actor: words[n].to_owned(), lift: HEAD }),
                n => Some(Look::Flag { flag: words[n].to_owned() }),
            };
            cx.actions.extend(acts::look(clip, look).map(|c| change(vec![c])));
        }
        if let (true, Some(kept)) = (was.back, was_camera) {
            cx.actions.extend(acts::look(clip, kept.look.clone()).map(|c| change(vec![c])));
        }
        let time = clip.content(f64::from(tick));
        let tip = Tip::new("Shakes", "As one held in the hand does. At 100% it is an explosion near by");
        let percent = |v: f64| format!("{v:.0}%");
        let mut was = Was::of(was_camera.map(|c| percent(acts::shakes(c, time))), &percent(acts::shakes(camera, time)));
        if let Some(v) = number_was(ui, "cine-camera-shake", tip, acts::shakes(camera, time) as f32, &mut was, |n| n.ends([0.0, 100.0]).step(0.25, 0).unit("%")) {
            cx.actions.push(drag(vec![acts::with(clip.id, What::Camera(Camera { shake: acts::shake(f64::from(v)), ..camera.clone() }))]));
        }
        if let (true, Some(kept)) = (was.back, was_camera) {
            cx.actions.push(change(vec![acts::with(clip.id, What::Camera(Camera { shake: kept.shake.clone(), ..camera.clone() }))]));
        }
        let mut names = vec!["none"];
        names.extend(of.line.cast.iter().map(|a| a.name.as_str()));
        let (on, other) = match &camera.stand {
            Stand::With { actor, .. } => (of.line.cast.iter().position(|a| a.name.eq_ignore_ascii_case(actor)).map(|n| n + 1), actor.as_str()),
            _ => (Some(0), ""),
        };
        let with = |c: &Camera| if let Stand::With { actor, .. } = &c.stand { actor.clone() } else { "none".to_owned() };
        let mut was = Was::of(was_camera.map(with), &with(camera));
        let tip = Tip::new("Follows", "Goes along with somebody, as far off as it is now");
        if let Some(n) = pick_was(ui, "cine-camera-with", tip, &names, on, other, recorded, Some(Icon::Target), &mut was) {
            put(cx, acts::follow(of.doc, clip, (n > 0).then(|| names[n])));
        }
        if was.back {
            cx.actions.extend(stands_back(clip, camera, was_camera));
        }
        // The rest shows once the shot has it.
        props(cx, clip, tick, &["position", "turn", "fov", "shake_shift", "shake_turn"]);
    }

    /// Any other bar.
    fn clip(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, clip: &Clip, tick: u32) {
        let ui = cx.ui;
        let kind = clip.what.kind();
        let head = match kind {
            Kind::Body => "What they do",
            Kind::Move => "Where they go",
            Kind::Face => "Their face",
            Kind::Weapon => "What they hold",
            Kind::Dialogue => "A line",
            Kind::Sound => "Sound",
            Kind::Light => "Light",
            Kind::Effect => "Effect",
            Kind::Title => "Title",
            Kind::Fade => "Fade",
            Kind::TimeOfDay => "Time of day",
            Kind::Event => "A moment for a script",
            Kind::Sequence | Kind::Folder | Kind::Camera => "Part",
        };
        if self.band(ui, "cine-clip", head) {
            self.name(cx, "cine-clip-name", Tip::new("Name", "What its bar is called"), &clip_name(clip), of, Words::Clip(clip.id), &clip.name);
            self.what(cx, of, clip);
            // The face has a row for each shape, made or not.
            let shapes = Shape::ALL.map(mouth_prop);
            props(cx, clip, tick, if kind == Kind::Face { &shapes } else { &[] });
        }
        if !self.band(ui, "cine-when", "When") {
            return;
        }
        let tip = Tip::new("Starts", "From the cinematic's start");
        if let Some(v) = number(ui, "cine-clip-at", tip, secs(clip.at), |n| n.ends([0.0, 3600.0]).step(0.02, 2).unit("s")) {
            let by = i64::from(ticks(v)) - i64::from(clip.at);
            cx.actions.push(drag(vec![Change::MoveClips { clips: vec![clip.id], by, to: None, ripple: Ripple::Off }]));
        }
        // A moment has no length.
        if kind != Kind::Event {
            lasts(cx, clip, of.was(clip));
        }
        let (comes, goes) = kind.fades();
        for (end, has, id, name, does, now) in [
            (0, comes, "cine-clip-in", "Fades in", "How long it takes to be there in full", clip.fade_in),
            (1, goes, "cine-clip-out", "Fades out", "How long it takes to be gone at its end", clip.fade_out),
        ] {
            if !has {
                continue;
            }
            if let Some(v) = number(ui, id, Tip::new(name, does), secs(now.ticks), |n| n.ends([0.0, secs(clip.len)]).step(0.02, 1).unit("s")) {
                let fade = Some(Fade { ticks: ticks(v).min(clip.len), ..now });
                cx.actions.push(drag(vec![if end == 0 { acts::fades(clip.id, fade, None) } else { acts::fades(clip.id, None, fade) }]));
            }
        }
        if kind == Kind::Body {
            let tip = Tip::new("Speed", "Half is half as fast, and its bar twice as long");
            if let Some(v) = number(ui, "cine-clip-speed", tip, (clip.speed * 100.0) as f32, |n| n.ends([5.0, 800.0]).step(0.5, 0).unit("%")) {
                cx.actions.push(drag(vec![Change::Speed { clip: clip.id, speed: f64::from(v) / 100.0, ripple: Ripple::Off }]));
            }
        }
        let mut does = !clip.mute;
        if check(ui, "cine-clip-on", Tip::new("In it", "Off, it stays here and does nothing"), "It plays", &mut does, None) {
            let mut set = line::set(clip.id);
            if let Change::SetClip { mute, .. } = &mut set {
                *mute = Some(!does);
            }
            cx.actions.push(change(vec![set]));
        }
    }

    /// What a bar is of: the fields its kind alone has.
    fn what(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, clip: &Clip) {
        let ui = cx.ui;
        let id = clip.id;
        let to = |what: What| change(vec![acts::with(id, what)]);
        match &clip.what {
            What::Body(Body::Animation { graph, animation, looped, anchor }) => {
                said(ui, "cine-graph", Tip::new("Out of", graph), leaf(graph), None);
                let plays = self.animations(cx.app, graph);
                let (names, off): (Vec<&str>, _) = match &plays {
                    Ok((_, all)) => (all.iter().map(|(n, _)| n.as_str()).collect(), None),
                    Err(why) => (Vec::new(), Some(why.as_str())),
                };
                let on = names.iter().position(|n| n.eq_ignore_ascii_case(animation));
                if let Some(n) = pick(ui, "cine-animation", Tip::new("Animation", "What their body does"), &names, on, animation, off) {
                    cx.actions.push(to(What::Body(Body::Animation { graph: graph.clone(), animation: names[n].to_owned(), looped: *looped, anchor: anchor.clone() })));
                }
                let mut again = *looped;
                if check(ui, "cine-animation-loops", Tip::new("Over again", "Starts again until its bar ends"), "Until its bar ends", &mut again, None) {
                    cx.actions.push(to(What::Body(Body::Animation { graph: graph.clone(), animation: animation.clone(), looped: again, anchor: anchor.clone() })));
                }
            }
            What::Body(Body::Recording { recording }) => said(ui, "cine-recording", Tip::new("Recorded", "What was kept when you played their part"), recording, None),
            What::Face(f) => {
                let now = f.expression.as_deref().unwrap_or_default();
                self.text(ui, "cine-expression", Tip::new("Look", "The name of an expression their model has"), "None", of.doc, Words::Expression(id), now);
                mouths(cx, of, clip, f);
            }
            What::Weapon(w) => {
                let path = w.weapon.as_deref().map_or("", |p| p.strip_prefix("weap:").unwrap_or(p)).to_owned();
                if let Some(path) = tag(cx, "cine-weapon", Tip::new("Weapon", "What is in their hands. None, and they are empty"), Icon::Weapon, &path, &["weap"]) {
                    cx.actions.push(to(What::Weapon(Weapon { weapon: (!path.is_empty()).then_some(path) })));
                }
            }
            What::Dialogue(l) => {
                if let Some(path) = tag(cx, "cine-line-sound", Tip::new("Sound", "What is heard"), Icon::Sound, &l.sound, &["snd!"]).filter(|p| !p.is_empty()) {
                    cx.actions.push(to(What::Dialogue(Line { sound: path, ..l.clone() })));
                }
                let mut names = vec!["Nobody"];
                names.extend(of.line.cast.iter().map(|a| a.name.as_str()));
                let on = l.speaker.as_deref().map_or(Some(0), |s| of.line.cast.iter().position(|a| a.name.eq_ignore_ascii_case(s)).map(|n| n + 1));
                let tip = Tip::new("Said by", "Whose mouth moves with it, and where it is heard from");
                if let Some(n) = pick(ui, "cine-line-who", tip, &names, on, l.speaker.as_deref().unwrap_or_default(), None) {
                    cx.actions.push(to(What::Dialogue(Line { speaker: (n > 0).then(|| names[n].to_owned()), ..l.clone() })));
                }
                self.text(ui, "cine-line-words", Tip::new("Subtitle", "The words under the picture"), "What they say", of.doc, Words::Subtitle(id), &l.subtitle);
                speaks(cx, of, clip, "Shape their mouth");
            }
            What::Sound(s) => match &s.source {
                SoundSource::Mix { mix } => said(ui, "cine-mix", Tip::new("Mix", "Made in the sound editor. The build makes a sound of it"), leaf(mix), None),
                SoundSource::Tag { sound, looped } => {
                    let takes: &[&str] = if *looped { &["lsnd", "snd!"] } else { &["snd!", "lsnd"] };
                    if let Some(path) = tag(cx, "cine-sound", Tip::new("Sound", "What is heard"), Icon::Sound, sound, takes).filter(|p| !p.is_empty()) {
                        // What a loop is, its class says.
                        let looped = tag_api::find_tag(cx.app.shown_tags(), &format!("lsnd:{path}")).is_some();
                        cx.actions.push(to(What::Sound(Sound { source: SoundSource::Tag { sound: path, looped }, ..s.clone() })));
                    }
                }
            },
            What::Light(l) => {
                if let Some(spot) = self.spot(cx, of, id, &l.spot) {
                    cx.actions.push(to(What::Light(Light { spot, ..l.clone() })));
                }
            }
            What::Effect(e) => {
                if let Some(path) = tag(cx, "cine-effect", Tip::new("Effect", "What is seen"), Icon::Effect, &e.effect, &["effe"]).filter(|p| !p.is_empty()) {
                    cx.actions.push(to(What::Effect(Effect { effect: path, ..e.clone() })));
                }
                if let Some(spot) = self.spot(cx, of, id, &e.spot) {
                    cx.actions.push(to(What::Effect(Effect { spot, ..e.clone() })));
                }
            }
            What::Title(t) => self.text(ui, "cine-title-words", Tip::new("Words", "What is on the screen"), "Words on the screen", of.doc, Words::Card(id), &t.text),
            What::Fade(c) => {
                let tip = Tip::new("Colour", "What the picture goes to");
                let mut shown = c.colour.map(|v| v as f32);
                let mut changed = false;
                land::property(ui, "cine-fade-colour", tip, None, |w| changed = field::colour(ui, "cine-fade-colour", tip, &mut shown, w, Mark::None, None));
                if changed {
                    cx.actions.push(drag(vec![acts::with(id, What::Fade(Colour { colour: shown.map(f64::from), ..c.clone() }))]));
                }
            }
            What::Event(e) => self.text(ui, "cine-call", Tip::new("Runs", "A line of script, once, as its bar starts"), "(print \"cinematic\")", of.doc, Words::Call(id), &e.call),
            What::Sequence(n) => said(ui, "cine-sequence", Tip::new("Plays", "Another timeline of this cinematic"), &n.sequence, None),
            What::Camera(_) | What::Move(_) | What::TimeOfDay(_) => {}
        }
    }

    /// Where a light or an effect is: by itself, on a mark or on somebody.
    fn spot(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, id: u64, spot: &Spot) -> Option<Spot> {
        let ui = cx.ui;
        let mut words = vec!["A place of its own"];
        words.extend(of.doc.flags.iter().map(|f| f.name.as_str()));
        words.extend(of.line.cast.iter().map(|a| a.name.as_str()));
        let marks = of.doc.flags.len();
        let (on, other) = match spot {
            Spot::Place { .. } => (Some(0), ""),
            Spot::Flag { flag } => (of.doc.flags.iter().position(|f| f.name.eq_ignore_ascii_case(flag)).map(|n| n + 1), flag.as_str()),
            Spot::Actor { actor, .. } => (of.line.cast.iter().position(|a| a.name.eq_ignore_ascii_case(actor)).map(|n| n + 1 + marks), actor.as_str()),
        };
        let picked = pick(ui, "cine-spot", Tip::new("Is at", "A place, a mark of the level or somebody, wherever they go"), &words, on, other, None);
        if let Spot::Actor { marker, .. } = spot {
            self.text(ui, "cine-spot-marker", Tip::new("On their", "A marker of their model. Empty, it is where they stand"), "Where they stand", of.doc, Words::Marker(id), marker);
        }
        Some(match picked? {
            0 => Spot::Place { position: Keyed::Fixed(drops::ahead(cx.app)), turn: Keyed::Fixed([0.0; 3]) },
            n if n <= marks => Spot::Flag { flag: words[n].to_owned() },
            n => Spot::Actor { actor: words[n].to_owned(), marker: String::new() },
        })
    }

    /// What graph `path` can play, read once.
    fn animations(&mut self, app: &App, path: &str) -> Plays {
        let key = format!("{}|{path}", app.session.map_name().unwrap_or_default());
        self.kept(key, || Ok((path.to_owned(), app.cinematic_animations(path)?)))
    }

    /// What `actor`'s own model can play, read once.
    fn plays(&mut self, app: &mut App, actor: &Actor) -> Plays {
        let key = format!("{}|{}|{:?}", app.session.map_name().unwrap_or_default(), actor.object, actor.tag);
        self.kept(key, || {
            let graph = app.cinematic_graph_of(actor).ok_or("The level does not have their model")?;
            let all = app.cinematic_animations(&graph)?;
            Ok((graph, all))
        })
    }

    fn kept(&mut self, key: String, read: impl FnOnce() -> Plays) -> Plays {
        match &self.plays {
            Some((of, plays)) if *of == key => plays.clone(),
            _ => {
                let plays = read();
                self.plays = Some((key, plays.clone()));
                plays
            }
        }
    }

    /// Somebody in it.
    fn actor(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, actor: &Actor) {
        let ui = cx.ui;
        if !self.band(ui, "cine-actor", "Part") {
            return;
        }
        let name = &actor.name;
        let set = |to: Actor| vec![Change::SetActor { actor: name.clone(), to }];
        self.name(cx, "cine-actor-name", Tip::new("Name", "What the part is called"), "Its name", of, Words::Actor(name.clone()), name);
        said(ui, "cine-actor-object", Tip::new("Played by", "What the level's scripts call who plays it"), &actor.object, None);
        if let Some((class, path)) = actor.tag_parts() {
            let (class, path) = (class.to_owned(), path.to_owned());
            if let Some(path) = tag(cx, "cine-actor-tag", Tip::new("Model", "The cinematic makes one of these"), Icon::Players, &path, &[class.as_str()]).filter(|p| !p.is_empty()) {
                cx.actions.push(change(set(Actor { tag: Some(format!("{class}:{path}")), ..actor.clone() })));
            }
        }
        let (at, _) = vector(ui, "cine-actor-at", Tip::new("Starts at", "Where they are before anything moves them"), actor.position.map(|v| v as f32), "", false, None);
        if let Some(at) = at {
            cx.actions.push(drag(set(Actor { position: at.map(f64::from), ..actor.clone() })));
        }
        if let Some(v) = number(ui, "cine-actor-yaw", Tip::new("Faces", "Which way they are turned"), actor.yaw.to_degrees() as f32, |n| n.step(0.5, 1).unit("\u{b0}")) {
            cx.actions.push(drag(set(Actor { yaw: f64::from(v).to_radians(), ..actor.clone() })));
        }
        if !self.band(ui, "cine-actor-does", "What they can do") {
            return;
        }
        let head = cx.app.cinematics.playhead;
        let plays = self.plays(cx.app, actor);
        let (names, off): (Vec<&str>, _) = match &plays {
            Ok((_, all)) => (all.iter().map(|(n, _)| n.as_str()).collect(), None),
            Err(why) => (Vec::new(), Some(why.as_str())),
        };
        let tip = Tip::new("Animation", "Puts the one you pick on their track, at the playhead");
        if let (Some(n), Ok((graph, all))) = (pick(ui, "cine-actor-add", tip, &names, None, "Add one", off), &plays) {
            let (animation, frames) = &all[n];
            cx.actions.push(change(vec![acts::animation(name, graph, animation, head, *frames)]));
        }
        let walks: Vec<&str> = of.doc.flags.iter().map(|f| f.name.as_str()).collect();
        let off = walks.is_empty().then_some("There is no mark to walk to. Add one in the level first");
        if let Some(n) = pick(ui, "cine-actor-go", Tip::new("Walks to", "They set off at the playhead, straight there"), &walks, None, "Pick a mark", off) {
            put(cx, acts::walk(of.doc, name, walks[n], head));
        }
        let still = (!cx.app.cinematic_can_look()).then_some("The game has to be running");
        land::acts(ui, |w| {
            if Button::new("cine-actor-possess", "Play as them", "You play their part in the game. Record keeps it").icon(Icon::Controller).width(w).off(still).show(ui) {
                cx.actions.push(act(CinematicAction::Possess(actor.object.clone())));
            }
        });
    }

    /// A track that is nobody's.
    fn track(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, id: u64) {
        let ui = cx.ui;
        let Ok(track) = of.line.main.track(id) else { return };
        if !self.band(ui, "cine-track", "Track") {
            return;
        }
        self.name(cx, "cine-track-name", Tip::new("Name", "What the track is called"), "Its name", of, Words::Track(id), &track.name);
        let (mut mute, mut solo, mut lock) = (track.mute, track.solo, track.lock);
        let changed = [
            check(ui, "cine-track-mute", Tip::new("Left out", "It stays here and does nothing"), "Does nothing", &mut mute, None),
            check(ui, "cine-track-solo", Tip::new("Only this", "Leaves out every other track"), "Leaves out the rest", &mut solo, None),
            check(ui, "cine-track-lock", Tip::new("Locked", "Nothing on it changes until it is unlocked"), "Nothing changes", &mut lock, None),
        ];
        if changed.contains(&true) {
            let [m, s, l] = changed;
            cx.actions.push(change(vec![Change::SetTrack { track: id, name: None, mute: m.then_some(mute), solo: s.then_some(solo), lock: l.then_some(lock) }]));
        }
    }

    /// A camera point of the package's.
    fn point(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, index: usize) {
        let ui = cx.ui;
        let Some(p) = of.doc.points.get(index) else { return };
        if !self.band(ui, "cine-point", "Camera point") {
            return;
        }
        said(ui, "cine-point-name", Tip::new("Name", "What shots call it"), &p.name, None);
        let used = line::uses_point(of.line, &p.name);
        said(ui, "cine-point-used", Tip::new("Used by", "The first shot that is taken from it"), used.as_deref().unwrap_or("No shot yet"), None);
        let (at, _) = vector(ui, "cine-point-at", Tip::new("Stands at", "Where it is in the level"), p.position, "", false, None);
        let (turn, _) = vector(ui, "cine-point-turn", Tip::new("Turned", "Round, up or down, and over to a side"), p.orientation.map(f32::to_degrees), "\u{b0}", false, None);
        if at.is_some() || turn.is_some() {
            let edit = Edit::PointSet { index, position: at, orientation: turn.map(|t| t.map(f32::to_radians)) };
            cx.actions.push(act(CinematicAction::AuthorDrag(edit)));
        }
        let head = cx.app.cinematics.playhead;
        land::acts(ui, |w| {
            if Button::new("cine-point-shot", "A shot from it", "Puts a shot from this camera at the playhead").icon(Icon::Camera).width(w).show(ui) {
                cx.actions.push(change(vec![acts::shot_from(&p.name, head)]));
            }
        });
        Self::gone(cx, Pick::Point(index));
    }

    /// A mark of the package's.
    fn flag(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, index: usize) {
        let ui = cx.ui;
        let Some(f) = of.doc.flags.get(index) else { return };
        if !self.band(ui, "cine-flag", "Mark in the level") {
            return;
        }
        said(ui, "cine-flag-name", Tip::new("Name", "What it is called"), &f.name, None);
        let used = line::uses_flag(of.line, &f.name);
        said(ui, "cine-flag-used", Tip::new("Used by", "The first thing that goes by it"), used.as_deref().unwrap_or("Nothing yet"), None);
        let (at, _) = vector(ui, "cine-flag-at", Tip::new("Is at", "Where it is in the level"), f.position, "", false, None);
        let round = number(ui, "cine-flag-yaw", Tip::new("Faces", "Which way somebody who stops there is turned"), f.facing[0].to_degrees(), |n| n.step(0.5, 1).unit("\u{b0}"));
        if at.is_some() || round.is_some() {
            let edit = Edit::FlagSet { index, position: at, facing: round.map(|r| [r.to_radians(), f.facing[1]]) };
            cx.actions.push(act(CinematicAction::AuthorDrag(edit)));
        }
        Self::gone(cx, Pick::Flag(index));
    }

    fn gone(cx: &mut Cx<'_, '_>, pick: Pick) {
        let ui = cx.ui;
        land::acts(ui, |w| {
            if Button::new("cine-gone", "Delete", "Takes it away").icon(Icon::Delete).width(w).show(ui) {
                cx.actions.extend(menus::remove(pick));
            }
        });
    }

    /// The level's own: what its script can hold, and the way to more.
    fn scripted(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mine = |cx: &mut Cx<'_, '_>| {
            land::acts(ui, |w| {
                if Button::new("cine-side-mine", "Make it mine", "Copies it into your package, where everything in it can change").icon(Icon::Copy).width(w).show(ui) {
                    cx.actions.push(act(CinematicAction::Mine));
                }
            });
        };
        let picked = cx.app.cinematics.picked.clone();
        if !matches!(picked, Some(Target::Shot(..) | Target::Actor(_) | Target::Call(_)))
            && let Some(index) = cx.app.cinematics.point
            && let Some(p) = cx.app.cinematics.level().and_then(|l| l.points.get(index)).cloned()
        {
            if self.band(ui, "cine-own-point", "Camera point") {
                said(ui, "cine-own-point-name", Tip::new("Name", "What the script calls it"), &p.name, None);
                let (at, _) = vector(ui, "cine-own-point-at", Tip::new("Stands at", "Where it is in the level"), p.position, "", false, None);
                let (turn, _) = vector(ui, "cine-own-point-turn", Tip::new("Turned", "Round, up or down, and over to a side"), p.orientation.map(f32::to_degrees), "\u{b0}", false, None);
                if at.is_some() || turn.is_some() {
                    cx.actions.push(act(CinematicAction::PointSet { index, position: at, orientation: turn.map(|t| t.map(f32::to_radians)) }));
                }
            }
            return;
        }
        let shot = match &picked {
            Some(Target::Shot(i, _)) => cx.app.cinematics.piece().and_then(|p| p.shots.iter().find(|s| s.index == *i)).cloned(),
            _ => None,
        };
        if let Some(shot) = shot {
            if !self.band(ui, "cine-own-shot", "Shot") {
                return;
            }
            picture(cx, shot.start);
            said(ui, "cine-own-shot-name", Tip::new("Name", "The camera point it is taken from"), shot.points.first().map_or("", String::as_str), None);
            let now = CutStyle::of(&shot);
            let on = STYLES.iter().position(|(s, ..)| *s == now);
            let off = (now == CutStyle::Other).then_some("This shot is an animation in the script");
            let words = STYLES.map(|(_, words, _)| words);
            if let Some(n) = pick(ui, "cine-own-in", Tip::new("Comes in", "How the camera goes from the shot before to this one"), &words, on, "As its animation says", off) {
                cx.actions.push(act(CinematicAction::SetStyle { shot: shot.index, style: STYLES[n].0 }));
            }
            if now != CutStyle::Cut && now != CutStyle::Other {
                let tip = Tip::new("Over", "How long the camera takes to get there from the shot before");
                let over = self.over.show(ui, &secs(shot.travel.unwrap_or(0)), |v| {
                    let mut changed = false;
                    land::property(ui, "cine-own-over", tip, None, |w| changed = Number::new("cine-own-over", tip, w).ends([0.0, 600.0]).step(0.02, 1).unit("s").show(ui, v));
                    changed
                });
                if let Some(v) = over {
                    cx.actions.push(act(CinematicAction::SetTravel { shot: shot.index, travel: ticks(v) }));
                }
            }
            let tip = Tip::new("Lasts", "What comes after it moves along");
            let fixed
 = shot.open.then_some("A script ends this shot when it is ready to");
            let lasts = self.lasts.show(ui, &secs(shot.ticks), |v| {
                let mut changed = false;
                land::property(ui, "cine-own-lasts", tip, None, |w| changed = Number::new("cine-own-lasts", tip, w).ends([0.1, 600.0]).step(0.02, 1).unit("s").off(fixed).show(ui, v));
                changed
            });
            if let Some(v) = lasts {
                cx.actions.push(act(CinematicAction::Retime { shot: shot.index, ticks: ticks(v).max(1) }));
            }
            mine(cx);
            return;
        }
        if !self.band(ui, "cine-own", "The cinematic") {
            return;
        }
        let row = cx.app.cinematics.row().map(|r| (r.name.clone(), r.timeline.ticks));
        let Some((name, length)) = row else { return };
        said(ui, "cine-own-name", Tip::new("Name", "What the level's scripts call it"), &name, None);
        let level = cx.app.session.map_name().unwrap_or_default().to_owned();
        said(ui, "cine-own-in-level", Tip::new("In", "The level it plays in"), &level, None);
        said(ui, "cine-own-long", Tip::new("Lasts", "As long as its script waits"), &seconds(length), None);
        land::say(ui, Level::Info, "This is the level's own script. Make it yours to change all of it");
        mine(cx);
    }
}

/// How long a bar is. What is after it moves along.
fn lasts(cx: &mut Cx<'_, '_>, clip: &Clip, saved: Option<&Clip>) {
    let tip = Tip::new("Lasts", "What comes after it moves along");
    let mut was = Was::of(saved.map(|c| seconds(c.len)), &seconds(clip.len));
    if let Some(v) = number_was(cx.ui, "cine-clip-lasts", tip, secs(clip.len), &mut was, |n| n.ends([0.1, 3600.0]).step(0.02, 1).unit("s")) {
        cx.actions.push(drag(vec![acts::lasts(clip, ticks(v))]));
    }
    if let (true, Some(saved)) = (was.back, saved) {
        cx.actions.push(change(vec![acts::lasts(clip, saved.len)]));
    }
}

/// The camera of a clip that is a shot.
fn camera_in(clip: &Clip) -> Option<&Camera> {
    if let What::Camera(camera) = &clip.what { Some(camera) } else { None }
}

/// Where a shot's camera goes, in the words its row says.
fn goes(moves: &Moves) -> String {
    match moves {
        Moves::Still => "Stands still".to_owned(),
        Moves::To(name) => format!("Travels to {name}"),
        Moves::Keys => "As its keys say".to_owned(),
        Moves::Path => "Along its path".to_owned(),
        Moves::Recorded => "As it was recorded".to_owned(),
        Moves::With(name) => format!("Along with {name}"),
    }
}

/// How a shot's camera sets off, in the words its row says.
fn eased(now: Option<Ease>) -> &'static str {
    match now {
        None => "At once",
        Some(now) => EASES.iter().find(|(e, ..)| *e == now).map_or("By hand", |(_, words, _)| *words),
    }
}

/// `clip`'s camera where `saved` has it stand and go, with the rest as it is.
fn stands_back(clip: &Clip, camera: &Camera, saved: Option<&Camera>) -> Option<Action> {
    let stand = saved?.stand.clone();
    Some(change(vec![acts::with(clip.id, What::Camera(Camera { stand, ..camera.clone() }))]))
}

/// How a shot that moves sets off and arrives. `kept` is what it was saved
/// with.
fn eases(cx: &mut Cx<'_, '_>, id: &str, clip: &Clip, now: Option<Ease>, kept: Option<Option<Ease>>) {
    let words = EASES.map(|(_, words, _)| words);
    let on = now.and_then(|now| EASES.iter().position(|(e, ..)| *e == now));
    // One with nothing to ease has nothing to put back either.
    let kept = kept.flatten().filter(|_| now.is_some());
    let mut was = Was::of(kept.map(|e| eased(Some(e)).to_owned()), eased(now));
    let off = now.is_none().then_some("It has nothing to ease: the camera does not go from one place to another");
    let tip = Tip::new("Eases", "How it sets off and arrives");
    if let Some(n) = pick_was(cx.ui, id, tip, &words, on, eased(now), off, Some(Icon::Curve), &mut was) {
        cx.actions.extend(acts::set_ease(clip, EASES[n].0).map(|c| change(vec![c])));
    }
    if let (true, Some(kept)) = (was.back, kept) {
        cx.actions.extend(acts::set_ease(clip, kept).map(|c| change(vec![c])));
    }
}

/// The button that shapes a mouth by what is said.
fn speaks(cx: &mut Cx<'_, '_>, of: &Of<'_>, clip: &Clip, words: &str) {
    let ui = cx.ui;
    let does = "Gives their face the shapes of the words where they are said, to change by hand. Without words, it follows the sound";
    let w = ui.content_region_avail()[0];
    let key = Bound::Panel("Shape the mouth of the picked line or face");
    if Button::new("cine-mouth", words, does).icon(Icon::Mouth).key(key).width(w).off(mute(of.line, clip)).show(ui) {
        cx.actions.push(act(CinematicAction::Mouth(clip.id)));
    }
    if let Some(who) = who_says(of.doc, of.line, clip) {
        land::say(ui, Level::Info, &who);
    }
    let whose = match &clip.what {
        What::Dialogue(_) => mouth::speaker(of.line, clip),
        _ => of.line.main.track_of(clip.id).ok().and_then(|t| of.line.main.actor_of(t.id)),
    };
    for why in whose.map_or(&[][..], |who| cx.app.cinematics.troupe.notes(who)) {
        land::say(ui, Level::Warning, why);
    }
}

/// The mouth of a face: the line's own, or how much of each shape there is
/// at the playhead.
fn mouths(cx: &mut Cx<'_, '_>, of: &Of<'_>, clip: &Clip, face: &Face) {
    let ui = cx.ui;
    let to = |face: Face| vec![acts::with(clip.id, What::Face(face))];
    let mut here = face.mouth.is_some();
    let tip = Tip::new("Mouth", "Off, it does what the sound of the line has for it. On, it makes the shapes set here. The build lays them over the animation their body plays");
    if check(ui, "cine-mouth-here", tip, "Shaped here", &mut here, None) {
        cx.actions.push(change(to(Face { mouth: here.then(Default::default), ..face.clone() })));
    }
    if let Some(mouth) = &face.mouth {
        let tick = inside(clip, cx.app.cinematics.shown_tick());
        for shape in Shape::ALL {
            let prop = mouth_prop(shape);
            let weight = mouth.get(shape);
            let name = PROPS.iter().find(|(p, _)| *p == prop).map_or(prop, |(_, words)| *words);
            let keyed = if weight.is_some_and(|w| w.is_keyed()) { "It has keys: a change here is one at the playhead" } else { "" };
            let now = weight.map_or(0.0, |w| w.at(clip.content(f64::from(tick))));
            let (by, unit, speed, decimals) = unit(prop);
            let tip = Tip::new(name, about(prop)).note(keyed);
            let made = number(ui, &format!("cine-prop-{prop}"), tip, (now * by) as f32, |n| n.step(speed, decimals).unit(unit).ends([0.0, 100.0]));
            let Some(value) = made.map(|v| (f64::from(v) / by).clamp(0.0, 1.0)) else { continue };
            let changes = if weight.is_some() {
                Some(vec![Change::SetProp { clip: clip.id, prop: prop.into(), at: tick, value: vec![value], key: false, ease: None }])
            } else {
                shaped(face, shape, value).map(to)
            };
            cx.actions.extend(changes.map(drag));
        }
    }
    speaks(cx, of, clip, "From the lines");
}

/// The values of a clip that take keys, as they are at `tick`, but for
/// those in `but`. Where one has keys, a change is one more.
fn props(cx: &mut Cx<'_, '_>, clip: &Clip, tick: u32, but: &[&str]) {
    let ui = cx.ui;
    for (prop, value) in clip.what.props() {
        if but.contains(&prop) {
            continue;
        }
        let name = PROPS.iter().find(|(p, _)| *p == prop).map_or(prop, |(_, words)| *words);
        let keyed = if value.times().is_empty() { "" } else { "It has keys: a change here is one at the playhead" };
        let tip = Tip::new(name, about(prop)).note(keyed);
        let id = format!("cine-prop-{prop}");
        let now = value.value(clip.content(f64::from(tick)));
        let (by, words, speed, decimals) = unit(prop);
        let made: Option<Vec<f64>> = match value {
            Prop::Three(_) => {
                let shown: [f32; 3] = std::array::from_fn(|i| (now.get(i).copied().unwrap_or_default() * by) as f32);
                if prop == "colour" {
                    let mut shown = shown;
                    let mut changed = false;
                    land::property(ui, &id, tip, None, |w| changed = field::colour(ui, &id, tip, &mut shown, w, Mark::None, None));
                    changed.then(|| shown.map(f64::from).to_vec())
                } else {
                    vector(ui, &id, tip, shown, words, false, None).0.map(|v| v.map(|v| f64::from(v) / by).to_vec())
                }
            }
            Prop::Number(_) => {
                let shown = (now.first().copied().unwrap_or_default() * by) as f32;
                let changed = number(ui, &id, tip, shown, |n| {
                    let n = n.step(speed, decimals).unit(words);
                    match ends(prop) {
                        Some(ends) => n.ends(ends),
                        None => n,
                    }
                });
                changed.map(|v| vec![f64::from(v) / by])
            }
        };
        if let Some(value) = made {
            cx.actions.push(drag(vec![Change::SetProp { clip: clip.id, prop: prop.into(), at: tick, value, key: false, ease: None }]));
        }
    }
}

/// The shot at `tick` in small: the ground, and where people stand in it.
fn picture(cx: &mut Cx<'_, '_>, tick: u32) {
    let ui = cx.ui;
    use crate::ui::kit::layout::{self, Pad};
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::EDGE, space::GROUP), |inner| {
            inner.band(PICTURE, |area| {
                if let Some(eye) = stage::eye(cx.app, tick) {
                    let stands = stage::stands(cx.app, tick);
                    let ([x, y], _) = area.corners();
                    let rect = [x, y, area.width(), area.height()];
                    crate::viewport::cinematics::framing(ui, rect, eye.at, eye.turn, eye.lens, &stands);
                }
            });
        });
    });
}

#[cfg(test)]
#[path = "side_tests.rs"]
mod tests;
