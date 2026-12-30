//! The pane at the right: the clips and the track that are picked, the sound
//! of the game it goes into, how it is heard there, and the finished sound.
//!
//! A number goes to the sound as it is dragged and is one step of Undo once
//! it is let go of ([`Held`]). Words go once they are typed.

mod changes;
mod looping;
mod record;

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;
use sound_edit::envelope::{Envelope, Fade, Point, SILENT_DB, Shape};
use sound_edit::fx::SourceRange;
use sound_edit::project::{Clip, Selection, Track};
use sound_edit::spectrogram::Scale;
use sound_edit::{Looping, Project, Target};

pub(super) use looping::join;
pub(super) use record::{leave, press};

use super::{Held, ask, chain, edit, heard, look, says_db, tracks};
use crate::app::audition::SoundInfo;
use crate::app::{Action, tag_api};
use crate::app::mixes::{ClipSet, Edit, LineOp, MixAction, TrackSet, Whose, heard_at, rounds};
#[cfg(feature = "native")]
use crate::app::shell::Doc;
use crate::ui::kit::button::{self, Button};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Change as Mark, Number, Shown, TagField, TagHit, TextField};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::rename::{self, Draft as NameDraft};
use crate::ui::kit::row::Row as FactRow;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::touch::scroll;
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

/// Where a sound with no sound of the game goes when it is saved: with a
/// path of its own, and without one.
const SAVED: [&str; 2] = ["Saved as a new sound of the package", "Save makes a new sound of it, called what its tab is"];
/// Said of a sound that has takes: this one is one of them, or one more.
const AGAIN: [&str; 2] = ["This take of it is saved over, the others stay", "Saved as one more take of it"];

/// Metres in a world unit.
const METRES: f64 = 3.048;
/// How far a distance's field goes, world units.
pub(super) const FAR: f32 = 500.0;
/// Where a sound with nothing to say how far it is heard starts at.
const REACH: [f64; 2] = [1.0, 20.0];

/// How each fade climbs, in [`Shape::ALL`]'s order.
const SHAPES: [&str; 5] = ["Straight", "As loud all through", "Soft at both ends", "Slow, then fast", "Fast, then slow"];

/// How the frequencies of a spectrogram are spread, in [`Scale::ALL`]'s
/// order.
const SCALES: [&str; 3] = ["As they sound", "Octave by octave", "Evenly"];

/// The words that are typed in a field, and whose they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Words {
    Clip(u64),
    Track(u64),
    /// The path of a new sound.
    Path,
}

struct Typed {
    mix: u64,
    whose: Words,
    words: String,
    /// Its field was drawn this frame.
    seen: bool,
}

/// The edit that puts `words` where `whose` says, or none when they are
/// what is there, or are none.
fn wrote(project: &Project, whose: Words, words: &str) -> Option<Edit> {
    let words = words.trim();
    if words.is_empty() {
        return None;
    }
    let name = Some(words.to_owned());
    match whose {
        Words::Clip(id) => project.clip(id).ok().filter(|c| c.name != words).map(|c| Edit::Clips { clips: vec![c.id], set: ClipSet { name, ..ClipSet::default() } }),
        Words::Track(id) => project.track(id).ok().filter(|t| t.name != words).map(|t| Edit::Track { track: t.id, set: TrackSet { name, ..TrackSet::default() } }),
        Words::Path => {
            let tag = words.replace('/', "\\");
            let was = project.target.clone();
            // The take was the other sound's, and so was the track.
            let looping = was.as_ref().and_then(|t| t.looping).map(|_| Looping::default());
            (was.as_ref().is_none_or(|t| t.tag != tag && content::package::short_path(&t.tag) != tag)).then(|| Edit::Target(Some(Target { tag, range: 0, permutation: 0, looping, every: None, when: None, ..was.unwrap_or_default() })))
        }
    }
}

/// A number that is 0 until it is changed, of one or of several.
struct Row<'a> {
    id: &'a str,
    name: &'a str,
    does: &'a str,
    ends: [f32; 2],
    places: usize,
    unit: &'static str,
    /// What the field shows for 1 of the document's.
    times: f64,
}

impl Row<'_> {
    /// What `values` were all changed to.
    fn show(&self, ui: &Ui, values: &[f64]) -> Option<f64> {
        let first = *values.first()?;
        let differs = values.iter().any(|v| *v != first);
        let tip = Tip::new(self.name, self.does);
        let mut shown = (first * self.times) as f32;
        let mut changed = false;
        let was = (differs || first != 0.0).then_some("0");
        let back = land::property(ui, self.id, tip, was, |w| {
            let field = Number::new(self.id, tip, w).ends(self.ends).step((self.ends[1] - self.ends[0]) / 400.0, self.places).unit(self.unit).differs(differs);
            changed = field.show(ui, &mut shown);
        });
        if back { Some(0.0) } else { (changed && shown.is_finite()).then(|| f64::from(shown) / self.times) }
    }
}

fn volume<'a>(id: &'a str, does: &'a str) -> Row<'a> {
    Row { id, name: "Volume", does, ends: [-60.0, 24.0], places: 1, unit: "dB", times: 1.0 }
}

fn sideways(id: &str) -> Row<'_> {
    Row { id, name: "Left or right", does: "-100 is all at the left, 100 all at the right", ends: [-100.0, 100.0], places: 0, unit: "", times: 100.0 }
}

/// A row with a tick, and `words` beside it. Whether it was pressed.
fn check(ui: &Ui, id: &str, tip: Tip<'_>, words: &str, on: &mut bool) -> bool {
    let mut hit = false;
    land::property(ui, id, tip, None, |_| hit = button::check(ui, id, &Tip { name: words, ..tip }, on, false, None));
    hit
}

/// A row that only says something.
fn said(ui: &Ui, id: &str, tip: Tip<'_>, words: &str) {
    land::property(ui, id, tip, None, |w| {
        Shown::new(id, tip, words, w).show(ui);
    });
}

/// How many points a volume line has, with a button that takes them away.
fn line(cx: &mut Cx<'_, '_>, id: u64, key: &str, whose: Whose, line: &Envelope) {
    let ui = cx.ui;
    let n = line.points().len();
    let words = match n {
        0 => "No points".to_owned(),
        1 => "Clear 1 point".to_owned(),
        n => format!("Clear {n} points"),
    };
    let does = "How loud it is along its length. Volume lines, over the tracks, draws it";
    let none = (n == 0).then_some("Turn Volume lines on over the tracks and press on the line");
    let mut hit = false;
    land::property(ui, key, Tip::new("Volume line", does), None, |w| {
        hit = Button::new(&format!("{key}-clear"), &words, "It is as loud all through as before them").width(w).beside_field().off(none).show(ui);
    });
    if hit {
        ask(cx, id, Edit::Line(vec![(whose, LineOp::Clear)]));
    }
}

/// The clips the pane is of: those that are picked, else those the picked
/// stretch is over.
fn clips<'a>(project: &'a Project, picked: &[u64], stretch: Option<&Selection>) -> Vec<&'a Clip> {
    if !picked.is_empty() {
        return picked.iter().filter_map(|c| project.clip(*c).ok()).collect();
    }
    let Some(s) = stretch else { return Vec::new() };
    let tracks = project.tracks.iter().filter(|t| s.tracks.contains(&t.id));
    tracks.flat_map(|t| &t.clips).filter(|c| c.at < s.to && c.end() > s.from).collect()
}

/// Where in its file the part of `clip` under `stretch` is.
pub(super) fn noise(clip: &Clip, stretch: Option<&Selection>) -> Result<SourceRange, &'static str> {
    const WHY: &str = "Drag over a part of the clip where only the noise is heard first";
    let s = stretch.ok_or(WHY)?;
    let (from, to) = (s.from.max(clip.at), s.to.min(clip.end()));
    if from >= to {
        return Err(WHY);
    }
    if clip.effects.reversed() || clip.frames() != clip.len {
        return Err("Take its Backwards and its Longer or shorter off first");
    }
    Ok(SourceRange { source: clip.source.clone(), from: clip.from + (from - clip.at), len: to - from })
}

/// Sound class `n` in plain words.
pub(super) fn class_words(n: u8) -> &'static str {
    match n {
        0 => "A shot that hits",
        1 => "An explosion",
        2 => "A shot that flies past",
        4 => "Firing a weapon",
        5 => "Drawing a weapon",
        6 => "Reloading",
        7 => "Firing with no ammunition",
        8 => "A weapon charging",
        9 => "A weapon overheating",
        10 => "A weapon's hum",
        11 => "Hitting with a weapon",
        12 => "A weapon's moving parts",
        13 => "A thing that is hit or falls",
        14 => "Small pieces landing",
        18 => "Footsteps",
        19 => "Speech in a fight",
        20 => "A body moving",
        22 => "A vehicle that hits something",
        23 => "An engine",
        24 => "A vehicle's moving parts",
        26 => "A door",
        28 => "A machine that moves",
        29 => "A machine that stands",
        32 => "Music",
        33 => "Nature, all round",
        34 => "Machines, all round",
        36 => "Huge, heard from anywhere",
        37 => "A thing that hums",
        38 => "Music of a cinematic",
        45 => "Cortana, in a mission",
        46 => "Cortana, in a cinematic",
        47 => "Speech of the mission",
        48 => "Speech in a cinematic",
        49 => "Noises of a cinematic",
        50 => "Something the game says",
        51 => "Menus and the display",
        52 => "A test",
        53 => "A test in many languages",
        _ => "Another kind",
    }
}

/// `reach` with its end `i` at `to`, the nearer still the nearer.
pub(super) fn reached(mut reach: [f64; 2], i: usize, to: f64) -> [f64; 2] {
    /// The least there is from one to the other.
    const APART: f64 = 0.1;
    reach[i] = to.max(0.0);
    if i == 0 {
        reach[1] = reach[1].max(reach[0] + APART);
    } else {
        reach[1] = reach[1].max(APART);
        reach[0] = reach[0].min(reach[1] - APART);
    }
    reach
}

#[derive(Default)]
pub(super) struct Side {
    /// The bands that are folded.
    shut: BTreeSet<&'static str>,
    typed: Option<Typed>,
    naming: Option<(u64, Words)>,
    clip_name: Option<NameDraft<(u64, Words, String)>>,
    track_name: Option<NameDraft<(u64, Words, String)>>,
    /// The sample beside the join that is looked at.
    near: Option<usize>,
    undone: changes::Undone,
}

/// Which of the takes it goes into of a sound that has some: `own`, the
/// level's, or one the package has. One more can be asked for where a save
/// puts it in the package. Whether there are any.
fn take(cx: &mut Cx<'_, '_>, id: u64, now: &Target, own: Option<&SoundInfo>) -> bool {
    let takes = cx.app.mix_takes(id);
    if takes.count == 0 {
        return false;
    }
    let named = |n: usize| own?.ranges.get(now.range)?.get(n)?.name.as_ref();
    let mut words: Vec<String> = (0..takes.count)
        .map(|n| match named(n) {
            Some(name) => format!("{} of {}, {name}", n + 1, takes.count),
            None => format!("{} of {}", n + 1, takes.count),
        })
        .collect();
    if takes.adds {
        words.push("One more".to_owned());
    }
    let ui = cx.ui;
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let tip = Tip::new("Take", "The game picks one of a sound's takes each time it plays");
    if let Some(permutation) = land::one_of(ui, "sound-into-take", tip, &words, now.permutation.min(words.len() - 1)) {
        ask(cx, id, Edit::Target(Some(Target { permutation, ..now.clone() })));
    }
    if takes.adds {
        land::say(ui, Level::Info, AGAIN[usize::from(now.permutation >= takes.count)]);
    }
    if takes.adds && (takes.own..takes.count).contains(&now.permutation) {
        let mut hit = false;
        let does = "The sound no longer has it, and the takes after it move up. The tracks here stay open, and go nowhere";
        land::acts(ui, |w| hit = Button::new("sound-into-take-out", "Take this take out", does).width(w).show(ui));
        if hit {
            cx.actions.push(Action::Mix(MixAction::TakeOut(id)));
        }
    }
    // The take has tracks of its own, which are not these.
    let here = cx.app.mixes.get(id).ok().and_then(|m| m.path.clone());
    if let Some(path) = takes.saved.filter(|p| Some(p) != here.as_ref()) {
        let mut open = false;
        let tip = Tip::new("Its tracks", "It was saved from the Sound screen");
        land::property(ui, "sound-into-tracks", tip, None, |w| open = Button::new("sound-into-open", "Open that take", "Its tracks, in a tab of their own").width(w).show(ui));
        if open {
            cx.actions.push(Action::Mix(MixAction::Open(path)));
        }
    }
    true
}

/// Which pitch range of the game's sound it goes into, of one that has
/// several.
fn pitch(cx: &mut Cx<'_, '_>, id: u64, now: &Target, own: &SoundInfo) {
    let ranges = own.ranges.len();
    if ranges < 2 {
        return;
    }
    let words: Vec<String> = (0..ranges)
        .map(|n| match own.range_names.get(n).cloned().flatten() {
            Some(name) => format!("{} of {ranges}, {name}", n + 1),
            None => format!("{} of {ranges}", n + 1),
        })
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let tip = Tip::new("Pitch range", "This sound has other takes for other pitches. The game picks the ones for how high it plays it");
    if let Some(range) = land::one_of(cx.ui, "sound-into-range", tip, &words, now.range.min(ranges - 1)) {
        // The other range has its own takes.
        ask(cx, id, Edit::Target(Some(Target { range, permutation: 0, ..now.clone() })));
    }
}

/// What the path of a tag dropped on the sound's own is: a sound, or the
/// first thing that a looping one plays round and round.
fn dropped(cx: &Cx<'_, '_>, path: &str) -> Target {
    let doc = cx.app.shown_tags();
    let looping = tag_api::find_tag(doc, &format!("lsnd:{path}")).and_then(|tag| rounds(doc, tag).first().map(|r| r.into));
    Target { looping, ..Target::new(path) }
}

/// Which of the takes that lie over one another at `clip` is heard, when it
/// is one of several.
fn takes(cx: &mut Cx<'_, '_>, id: u64, clip: &Clip) {
    let Ok(mix) = cx.app.mixes.get(id) else { return };
    let over = |c: &&Clip| c.take && c.at < clip.end() && c.end() > clip.at;
    let track = mix.project().tracks.iter().find(|t| t.clips.iter().any(|c| c.id == clip.id));
    let all: Vec<(u64, String)> = track.filter(|_| clip.take).into_iter().flat_map(|t| &t.clips).filter(over).map(|c| (c.id, c.name.clone())).collect();
    if all.len() < 2 {
        return;
    }
    let words: Vec<&str> = all.iter().map(|t| t.1.as_str()).collect();
    let on = all.iter().position(|t| t.0 == clip.id).unwrap_or(0);
    let tip = Tip::new("Take", "The takes recorded over one another here. The one that is picked is heard, and the others stay and are not");
    if let Some(n) = land::one_of(cx.ui, "sound-clip-take", tip, &words, on) {
        ask(cx, id, Edit::UseTake(all[n].0));
    }
}

impl Side {
    pub(super) fn rename(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        let Ok(mix) = cx.app.mixes.get(id) else { return };
        let whose = match mix.picked.as_slice() {
            [clip] => Some(Words::Clip(*clip)),
            [] if mix.stretch.is_none() => mix.lane.or_else(|| mix.project().tracks.first().map(|t| t.id)).map(Words::Track),
            _ => None,
        };
        if let Some(whose) = whose {
            self.naming = Some((id, whose));
            self.shut.remove(match whose { Words::Clip(_) => "sound-clips", _ => "sound-track" });
            cx.show_pane(super::PROPERTIES);
            crate::perf::keep_drawing("sound rename");
        }
    }

    /// The pane of sound `id`, with `point` its volume point that is picked.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: u64, point: Option<(Whose, usize)>, held: &mut Held) {
        let (ui, room) = (cx.ui, cx.room);
        let Ok(mix) = cx.app.mixes.get(id) else { return };
        let (project, picked, stretch, lane) = (mix.project().clone(), mix.picked.clone(), mix.stretch.clone(), mix.lane);
        scroll(ui, "##sound-side", room, || {
            self.record(cx, id);
            if project.tracks.iter().all(|t| t.clips.is_empty()) {
                self.needs(cx, id);
            }
            if let Some((whose, n)) = point {
                self.point(cx, id, &project, whose, n, held);
            }
            self.changes(cx, id, &project);
            let clips = clips(&project, &picked, stretch.as_ref());
            if !clips.is_empty() {
                self.clips(cx, id, &clips, stretch.as_ref(), held);
            }
            // The one that M and S are on.
            if let Some(track) = lane.and_then(|t| project.track(t).ok()).or(project.tracks.first()) {
                self.track(cx, id, track, held);
            }
            self.round(cx, id, &project, held);
            self.goes(cx, id, &project, held);
            self.heard(cx, id);
            self.whole(cx, id, &project, held);
        });
        let busy = ui.is_any_item_active();
        if let Some(t) = self.typed.take_if(|t| !(t.seen && busy)) {
            let one = cx.app.mixes.get(t.mix).ok().and_then(|m| wrote(m.project(), t.whose, &t.words));
            if let Some(one) = one {
                ask(cx, t.mix, one);
            }
        }
        if let Some(t) = &mut self.typed {
            t.seen = false;
        }
    }

    /// What a sound with nothing on its tracks has still to be given before
    /// the game plays it.
    fn needs(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        let ui = cx.ui;
        if !self.band(ui, "sound-needs", "Still needs", "") {
            return;
        }
        FactRow::new("sound-needs-take", "A take").icon(Icon::Wave).subtitle("Silent until it has one").show(ui);
        let mut hit = false;
        land::acts(ui, |w| hit = Button::new("sound-needs-bring", "Bring in", "Puts a WAV or a FLAC on its first track").width(w).show(ui));
        if hit {
            super::import(cx, id);
        }
        let (icon, words) = match cx.app.mix_reach(id) {
            Some([near, far]) => (Icon::Done, format!("Full to {near:.0}, gone at {far:.0} units")),
            None => (Icon::Info, "Its kind says. Open a level to see it here".to_owned()),
        };
        FactRow::new("sound-needs-reach", "How far it carries").icon(icon).subtitle(&words).show(ui);
    }

    /// A band's head. Whether it is open.
    fn band(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str) -> bool {
        let mut open = !self.shut.contains(id);
        form::band(ui, id, words, note, &mut open);
        if open {
            self.shut.remove(id);
        } else {
            self.shut.insert(id);
        }
        open
    }

    /// A clip or track gives up its draft after the rename or a cancellation.
    fn name(&mut self, cx: &mut Cx<'_, '_>, id: &str, mix: u64, whose: Words, now: &str) {
        let ui = cx.ui;
        let slot = match whose {
            Words::Clip(_) => &mut self.clip_name,
            Words::Track(_) => &mut self.track_name,
            Words::Path => return,
        };
        let target = (mix, whose, now.to_owned());
        if slot.as_ref().is_none_or(|draft| draft.of != target) {
            *slot = Some(NameDraft::new(target, now).unfocused());
        }
        let draft = slot.as_mut().expect("sound name draft");
        if self.naming.take_if(|asked| *asked == (mix, whose)).is_some() {
            draft.focus();
        }
        let tip = Tip::new("Name", "What it is called here");
        let mut finished = false;
        land::property(ui, id, tip, None, |w| {
            let field = TextField::new(id, tip, "Its name", w);
            finished = draft.show_checked(ui, field, |name| {
                let edit = wrote(cx.app.mixes.get(mix)?.project(), whose, name).ok_or("This item is no longer available to rename")?;
                cx.app.mix_edit(mix, edit, None).map(drop)
            }).is_some();
            if !finished && rename::focused(ui) {
                draft.focus();
            }
        });
        if finished {
            *slot = None;
        }
    }

    /// The path of a sound that has not been saved as an asset yet.
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, ui: &Ui, id: &str, tip: Tip<'_>, hint: &str, mix: u64, whose: Words, now: &str) {
        let mut words = match self.typed.as_mut().filter(|t| t.whose == whose && t.mix == mix) {
            Some(t) => {
                t.seen = true;
                t.words.clone()
            }
            None => now.to_owned(),
        };
        let mut changed = false;
        let mut cancelled = false;
        land::property(ui, id, tip, None, |w| {
            changed = TextField::new(id, tip, hint, w).show(ui, &mut words);
            cancelled = crate::ui::kit::rename::finish(ui, true) == Some(false);
        });
        if cancelled {
            self.typed.take_if(|t| t.whose == whose && t.mix == mix);
        } else if changed {
            self.typed = Some(Typed { mix, whose, words, seen: true });
        }
    }

    /// The volume point that is picked.
    fn point(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, whose: Whose, n: usize, held: &mut Held) {
        let ui = cx.ui;
        let Some(point) = whose.line(project).and_then(|l| l.points().get(n)).copied() else { return };
        if !self.band(ui, "sound-point", "Volume point", "") {
            return;
        }
        let to = |to: Point| Edit::Line(vec![(whose, LineOp::Move(vec![(n, to)]))]);
        let does = "How much louder or quieter it is there. -96 is silence";
        let level = Row { id: "sound-point-level", name: "Level", does, ends: [SILENT_DB as f32, 24.0], places: 1, unit: "dB", times: 1.0 };
        if let Some(db) = level.show(ui, &[point.db]) {
            cx.actions.push(edit(id, to(Point { db, ..point }), Some(held.run())));
        }
        let (rate, of) = (project.rate, if let Whose::Clip(clip) = whose { project.clip(clip).map_or(0, Clip::frames) } else { project.end() });
        let tip = Tip::new("At", "When it is, from the start of its clip, or of the sound for a track's");
        let mut at = tracks::secs(point.at, rate);
        let mut changed = false;
        land::property(ui, "sound-point-at", tip, None, |w| {
            let field = Number::new("sound-point-at", tip, w).ends([0.0, tracks::secs(of, rate)]).step(0.01, 3).unit("s");
            changed = field.show(ui, &mut at);
        });
        if changed && at.is_finite() {
            cx.actions.push(edit(id, to(Point { at: tracks::frames(at, rate), ..point }), Some(held.run())));
        }
    }

    fn clips(&mut self, cx: &mut Cx<'_, '_>, id: u64, clips: &[&Clip], stretch: Option<&Selection>, held: &mut Held) {
        let ui = cx.ui;
        let [first, more @ ..] = clips else { return };
        let words = if more.is_empty() { "Clip".to_owned() } else { format!("{} clips", clips.len()) };
        if !self.band(ui, "sound-clips", &words, "") {
            return;
        }
        let rate = cx.app.mixes.get(id).map_or(1, |m| m.rate());
        let ids: Vec<u64> = clips.iter().map(|c| c.id).collect();
        let set = |set: ClipSet| Edit::Clips { clips: ids.clone(), set };
        if more.is_empty() {
            self.name(cx, "sound-clip-name", id, Words::Clip(first.id), &first.name);
            takes(cx, id, first);
        }
        let gains: Vec<f64> = clips.iter().map(|c| c.gain_db).collect();
        if let Some(db) = volume("sound-clip-volume", "Louder or quieter than it came").show(ui, &gains) {
            cx.actions.push(edit(id, set(ClipSet { gain_db: Some(db), ..ClipSet::default() }), Some(held.run())));
        }
        let pans: Vec<f64> = clips.iter().map(|c| c.pan).collect();
        if let Some(pan) = sideways("sound-clip-pan").show(ui, &pans) {
            cx.actions.push(edit(id, set(ClipSet { pan: Some(pan), ..ClipSet::default() }), Some(held.run())));
        }
        // No longer than the shortest of them.
        let longest = clips.iter().map(|c| tracks::secs(c.frames(), rate)).fold(f32::INFINITY, f32::min).max(0.001);
        for (key, name, does, up) in [
            ("sound-clip-rise", "Fade in", "How long it takes to come up from silence", true),
            ("sound-clip-fall", "Fade out", "How long it takes to go down to silence", false),
        ] {
            let of = |c: &Clip| if up { c.fade_in } else { c.fade_out };
            let to = |fade: Fade| if up { ClipSet { fade_in: Some(fade), ..ClipSet::default() } } else { ClipSet { fade_out: Some(fade), ..ClipSet::default() } };
            let was = of(first);
            let lens: Vec<f64> = clips.iter().map(|c| f64::from(tracks::secs(of(c).len, rate))).collect();
            if let Some(len) = (Row { id: key, name, does, ends: [0.0, longest], places: 3, unit: "s", times: 1.0 }).show(ui, &lens) {
                let fade = Fade::new(tracks::frames(len as f32, rate), was.shape);
                cx.actions.push(edit(id, set(to(fade)), Some(held.run())));
            }
            if was.len > 0 && clips.iter().all(|c| of(c) == was) {
                let on = Shape::ALL.iter().position(|s| *s == was.shape).unwrap_or(0);
                if let Some(n) = land::choice(ui, &format!("{key}-shape"), Tip::new("Goes", "How it gets there"), &SHAPES, on) {
                    ask(cx, id, set(to(Fade::new(was.len, Shape::ALL[n]))));
                }
            }
        }
        let mut out = clips.iter().all(|c| c.mute);
        if check(ui, "sound-clip-out", Tip::new("Heard", "It stays here and is not heard"), "Leave it out", &mut out) {
            ask(cx, id, set(ClipSet { mute: Some(out), ..ClipSet::default() }));
        }
        if more.is_empty() {
            line(cx, id, "sound-clip-line", Whose::Clip(first.id), &first.volume);
            chain::draw(cx, id, Whose::Clip(first.id), &first.effects, noise(first, stretch), held);
        }
    }

    fn track(&mut self, cx: &mut Cx<'_, '_>, id: u64, track: &Track, held: &mut Held) {
        let ui = cx.ui;
        if !self.band(ui, "sound-track", "Track", &track.name) {
            return;
        }
        let set = |set: TrackSet| Edit::Track { track: track.id, set };
        self.name(cx, "sound-track-name", id, Words::Track(track.id), &track.name);
        if let Some(db) = volume("sound-track-volume", "Louder or quieter, every clip on it").show(ui, &[track.gain_db]) {
            cx.actions.push(edit(id, set(TrackSet { gain_db: Some(db), ..TrackSet::default() }), Some(held.run())));
        }
        if let Some(pan) = sideways("sound-track-pan").show(ui, &[track.pan]) {
            cx.actions.push(edit(id, set(TrackSet { pan: Some(pan), ..TrackSet::default() }), Some(held.run())));
        }
        let (mut out, mut alone) = (track.mute, track.solo);
        if check(ui, "sound-track-out", Tip::new("Heard", "It stays here and is not heard"), "Leave it out", &mut out) {
            ask(cx, id, set(TrackSet { mute: Some(out), ..TrackSet::default() }));
        }
        if check(ui, "sound-track-alone", Tip::new("Others", "Leaves out every track that is not alone"), "Play it alone", &mut alone) {
            ask(cx, id, set(TrackSet { solo: Some(alone), ..TrackSet::default() }));
        }
        line(cx, id, "sound-track-line", Whose::Track(track.id), &track.volume);
        let shown = cx.app.mixes.get(id).map(|m| m.look.clone()).unwrap_or_default();
        let mut on = shown.spectrograms.contains(&track.id);
        if check(ui, "sound-track-heard", Tip::new("Shows", "Which notes are in it, the low ones at the foot and the loud ones light"), "Its spectrogram", &mut on) {
            heard(cx.app, id, track.id);
        }
        if on {
            let tip = Tip::new("Up it goes", "How the notes are spread from its foot to its top, on every track that shows one");
            let at = Scale::ALL.iter().position(|s| *s == shown.scale).unwrap_or(0);
            if let Some(n) = land::choice(ui, "sound-scale", tip, &SCALES, at) {
                look(cx.app, id, |l| l.scale = Scale::ALL[n]);
            }
        }
        chain::draw(cx, id, Whose::Track(track.id), &track.effects, Err("Pick a clip for this one: it learns the noise from a part of its file"), held);
    }

    /// The sound of the game it goes into.
    fn goes(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, held: &mut Held) {
        let ui = cx.ui;
        if !self.band(ui, "sound-goes", "Goes into", "") {
            return;
        }
        let own = cx.app.mix_own(id);
        let now = project.target.clone();
        let path = now.as_ref().map_or("", |t| t.tag.as_str());
        let looping = now.as_ref().is_some_and(|t| t.looping.is_some());
        let to = |target: Target| Edit::Target(Some(target));
        let tip = Tip::new("Sound", "The game's sound this is saved over, or the path of a new one").note("Drag another onto it from the Library");
        let mut hit = None;
        land::property(ui, "sound-into", tip, None, |width| {
            hit = TagField { id: "sound-into", tip, icon: Icon::Sound, path, class: if looping { "lsnd" } else { "snd!" }, missing: false, takes: &["snd!", "lsnd"], width, change: Mark::None, off: None }.show(ui);
        });
        match hit {
            Some(TagHit::Pick) => cx.show_pane("library"),
            Some(TagHit::Open) if looping => {
                let tag = tag_api::find_tag(cx.app.shown_tags(), &format!("lsnd:{path}"));
                cx.actions.extend(tag.map(Action::OpenTagBeside));
            }
            Some(TagHit::Open) => cx.actions.extend(own.as_ref().map(|o| Action::OpenTagBeside(o.tag))),
            Some(TagHit::Clear) => ask(cx, id, Edit::Target(None)),
            // Its kind, distances and pitch are its own again.
            Some(TagHit::Drop(path)) => {
                let target = dropped(cx, &path);
                ask(cx, id, to(target));
            }
            None => {}
        }
        if let Some(now) = now.as_ref().filter(|t| looping && cx.app.has_loop(&t.tag)) {
            self.goes_round(cx, id, now, own.as_ref().map(|o| &o.info), held);
            return;
        }
        let Some(own) = own else {
            self.text(ui, "sound-into-path", Tip::new("New sound", "The path of a sound that is not in this level: folders, then its name"), "sounds\\my_sound", id, Words::Path, content::package::short_path(path));
            self.repeats(cx, id, project);
            if let Some(now) = now.as_ref().filter(|_| looping) {
                self.goes_round(cx, id, now, None, held);
                return;
            }
            let again = now.as_ref().is_some_and(|now| take(cx, id, now, None));
            if !again {
                land::say(ui, Level::Info, SAVED[usize::from(now.is_none())]);
            }
            if let Some(now) = &now {
                self.kind(cx, id, now, None, held);
            }
            return;
        };
        let Some(now) = now else { return };
        pitch(cx, id, &now, &own.info);
        take(cx, id, &now, Some(&own.info));
        self.kind(cx, id, &now, Some(&own.info), held);
    }

    /// What kind of sound it is, how far it is heard and how its pitch
    /// varies. A field left alone keeps what the game's sound has.
    fn kind(&mut self, cx: &mut Cx<'_, '_>, id: u64, now: &Target, own: Option<&SoundInfo>, held: &mut Held) {
        use ::workspace::import::{DEFAULT_CLASS, class_name, class_of};
        let ui = cx.ui;
        let to = |target: Target| Edit::Target(Some(target));
        let kinds: Vec<u8> = (0..=u8::MAX).filter(|n| class_name(*n).is_some()).collect();
        let usual = format!("As it is: {}", class_words(own.map_or(DEFAULT_CLASS, |i| i.class)));
        let words: Vec<&str> = std::iter::once(usual.as_str()).chain(kinds.iter().map(|n| class_words(*n))).collect();
        let set = now.class.as_deref().and_then(|c| class_of(c).ok());
        let on = set.and_then(|c| kinds.iter().position(|n| *n == c)).map_or(0, |n| n + 1);
        let tip = Tip::new("Kind", "The game sets how loud it is, what it turns down and how many play at once by this");
        if let Some(n) = land::choice(ui, "sound-into-kind", tip, &words, on)
            && n != on
        {
            let class = n.checked_sub(1).and_then(|n| class_name(kinds[n])).map(str::to_owned);
            ask(cx, id, to(Target { class, ..now.clone() }));
        }
        let reach = cx.app.mix_reach(id);
        let known = reach.unwrap_or(REACH);
        let was = now.distance.is_some().then_some("As it is");
        for (i, key, name, does) in [
            (0, "sound-into-near", "Full to", "How near it is at its loudest"),
            (1, "sound-into-far", "Gone by", "How far away it is silent"),
        ] {
            let tip = Tip::new(name, does);
            let unit = format!("units, {:.1} m", known[i] * METRES);
            let mut shown = known[i] as f32;
            let mut changed = false;
            let back = land::property(ui, key, tip, was, |w| changed = Number::new(key, tip, w).ends([0.0, FAR]).step(0.05, 1).unit(&unit).show(ui, &mut shown));
            if back {
                ask(cx, id, to(Target { distance: None, ..now.clone() }));
            } else if changed && shown.is_finite() {
                let distance = Some(reached(known, i, f64::from(shown)));
                cx.actions.push(edit(id, to(Target { distance, ..now.clone() }), Some(held.run())));
            }
        }
        if reach.is_none() {
            land::say(ui, Level::Info, "Its kind says how far it is heard. Open a level to see it here");
        }
        let bend = now.pitch_cents.or(own.and_then(|i| i.playback).map(|p| p.pitch_cents)).unwrap_or([0, 0]);
        let was = now.pitch_cents.is_some().then_some("As it is");
        for (i, key, name, does, sign) in [
            (0, "sound-into-low", "Lower by up to", "How much lower it may play, so it does not sound the same twice", -1.0),
            (1, "sound-into-high", "Higher by up to", "How much higher it may play, so it does not sound the same twice", 1.0),
        ] {
            let tip = Tip::new(name, does);
            let mut shown = (f32::from(bend[i]) * sign / 100.0).max(0.0);
            let mut changed = false;
            let back = land::property(ui, key, tip, was, |w| changed = Number::new(key, tip, w).ends([0.0, 12.0]).step(0.02, 1).unit("semitones").show(ui, &mut shown));
            if back {
                ask(cx, id, to(Target { pitch_cents: None, ..now.clone() }));
            } else if changed && shown.is_finite() {
                let mut bend = bend;
                bend[i] = (shown * sign * 100.0).round() as i16;
                // One that was all higher or all lower is held at none.
                let bend = [bend[0].min(bend[1]), bend[1].max(bend[0])];
                cx.actions.push(edit(id, to(Target { pitch_cents: Some(bend), ..now.clone() }), Some(held.run())));
            }
        }
    }

    /// How it is heard in the game.
    fn heard(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        let ui = cx.ui;
        if !self.band(ui, "sound-heard", "In the game", "") {
            return;
        }
        let reach = cx.app.mix_reach(id);
        let Ok(mix) = cx.app.mixes.get_mut(id) else { return };
        let mut away = mix.away.map(|v| v as f32);
        let tip = Tip::new("From", "How far off you stand. Play turns it down here as the game does there");
        if land::optional(ui, "sound-away", tip, "Close up", 10.0, &mut away, |f| f.ends([0.0, FAR]).step(0.05, 1).unit("units")) {
            mix.away = away.map(f64::from);
            cx.app.mix_follow(id);
        }
        if let Some(away) = away {
            let words = reach.map_or_else(|| "Open a level to know".to_owned(), |reach| chain::says_heard(heard_at(reach, f64::from(away))));
            said(ui, "sound-away-level", Tip::new("There it is", "How loud the game plays it at that distance"), &words);
        }
        try_it(cx, id);
    }

    /// The finished sound: what every track goes through.
    fn whole(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, held: &mut Held) {
        let ui = cx.ui;
        if !self.band(ui, "sound-whole", "Finished sound", "") {
            return;
        }
        if let Some(db) = volume("sound-whole-volume", "Louder or quieter, all of it").show(ui, &[project.gain_db]) {
            cx.actions.push(edit(id, Edit::Volume(db), Some(held.run())));
        }
        let level = cx.app.mixes.get(id).ok().and_then(|m| m.level());
        let loudest = match level {
            Some(l) if l.peak > 0.0 => says_db(20.0 * f64::from(l.peak).log10()),
            Some(_) => "Silent".to_owned(),
            None => "Working it out".to_owned(),
        };
        said(ui, "sound-whole-peak", Tip::new("Loudest", "0 dB is the most a file can hold. What is over it is cut off"), &loudest);
        land::acts(ui, |w| {
            if Button::new("sound-whole-even", "Even out", "Brings its loudest point just under what a file can hold").icon(Icon::Flatten).width(w).show(ui) {
                chain::even(cx, id);
            }
        });
        chain::draw(cx, id, Whose::Mix, &project.effects, Err("Pick a clip for this one: it learns the noise from a part of its file"), held);
    }
}

/// Hear it in the running game, and start one that has it: a sound of a
/// package is in the level only once the package is built on it, which Play
/// does not do.
#[cfg(feature = "native")]
fn try_it(cx: &mut Cx<'_, '_>, id: u64) {
    let ui = cx.ui;
    let Ok(mix) = cx.app.mixes.get(id) else { return };
    let package = mix.package().map(str::to_owned);
    let behind = package.is_some() && mix.is_changed();
    let map = cx.app.loaded_map().map(str::to_owned);
    let mut start = false;
    let off = match (&package, &map) {
        (None, _) => Some("Save it first"),
        (_, None) => Some("Open the level to hear it in first"),
        _ => None,
    };
    land::acts(ui, |w| {
        let does = "Builds its package on this level and starts the game there. Once it is saved, Play brings it too";
        start = Button::new("sound-in-level", "Start the level with it", does).icon(Icon::Level).width(w).off(off).show(ui);
    });
    if let (true, Some(package), Some(map)) = (start, package, map) {
        let params = serde_json::json!({"id": package, "map": map});
        cx.actions.push(Action::PackageCommand { method: studio_proto::method::PACKAGE_PLAY, params });
    }
    let doc = Doc::Sound(id);
    let off = cx.app.in_game_off(doc);
    land::acts(ui, |w| {
        if game(w).off(off.as_deref()).show(ui) {
            cx.actions.push(Action::PreviewInGame(Some(doc)));
        }
    });
    if behind {
        land::say(ui, Level::Info, "The game has it as it was last saved. Save it, then press Play");
    }
    if !cx.app.pairing.game_audio {
        land::say(ui, Level::Info, "The game Studio starts is silent until Game audio is on: in the Game menu, or beside Play once a sound is saved");
    }
}

/// No game runs beside the page: the finished sound as a file, in its place.
#[cfg(not(feature = "native"))]
fn try_it(cx: &mut Cx<'_, '_>, id: u64) {
    let ui = cx.ui;
    land::acts(ui, |w| {
        game(w).off(Some("Not in the browser: no game runs beside the page")).show(ui);
    });
    let mut hit = false;
    land::acts(ui, |w| {
        let does = "Gives you the finished sound as a WAV, or its start, its loop and its end. Its tracks are not in it: Save keeps those";
        hit = Button::new("sound-download", "Download it", does).icon(Icon::Download).width(w).show(ui);
    });
    if hit {
        cx.actions.push(Action::Mix(MixAction::Download(id)));
    }
}

fn game(w: f32) -> Button<'static> {
    let does = "Plays it in the running game, that far in front of the player";
    Button::new("sound-in-game", "Hear it in the game", does).icon(Icon::Headset).width(w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearer_distance_stays_the_nearer() {
        for (i, to) in [(0, 50.0), (0, 0.0), (1, 0.0), (1, 1.0), (1, 90.0)] {
            let [near, far] = reached([2.0, 30.0], i, to);
            assert!(near >= 0.0 && near < far, "{i} {to}: {near} {far}");
        }
        assert_eq!(reached([2.0, 30.0], 0, 5.0), [5.0, 30.0]);
    }

    #[test]
    fn every_kind_of_sound_has_words_of_its_own() {
        let mut seen = BTreeSet::new();
        for n in (0..=u8::MAX).filter(|n| ::workspace::import::class_name(*n).is_some()) {
            let words = class_words(n);
            assert!(words != class_words(u8::MAX) && seen.insert(words), "{n}: {words}");
        }
    }
}
