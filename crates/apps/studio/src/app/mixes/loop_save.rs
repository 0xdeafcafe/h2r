//! Saving into a looping sound: one the open level has, or one of the
//! package's own. A document with its loop marked is up to three sounds, its
//! start, its loop and its end. One that goes in as the way out of a track's
//! alternate, or as a detail, is one sound. A sound that is there already is
//! saved over, each as `mix_save` does. One that is not is a new sound of the
//! package, and the looping sound is told of it:
//!
//! - One of the package's own is a file that says what its fields are
//!   (`workspace::loop_file`), which its first save makes.
//! - One of the level's is changed by patches of the package, its new rows
//!   and then its fields. They are kept apart from other patches of it by
//!   their label.
//!
//! ```text
//! sounds/<name>-<hash>.wav         a new part, and another for each
//! sounds/<name>-<hash>.lsnd.yaml   a looping sound of the package's own
//! sources/music/<its path>/        the documents
//! ```
//!
//! The game plays three tracks of a looping sound at once. Each has what it
//! usually plays and may have an alternate, with a way in and a way out.
use std::path::PathBuf;

use ::workspace::loop_file::{DETAILS, EXTENSION, LoopFile, MOST_TRACKS, SOUNDS, TRACKS};
use ::workspace::patches::{self, Patch};
use ::workspace::{BlockLine, Op, SetLine};
use content::package::Kind;
use map::TagId;
use sound_edit::mixdown::mixdown_of;
use sound_edit::{Looping, Target, Wave, When};

use super::super::audition::sound_named;
use super::super::lsnd::{self, LSND};
use super::super::sound_replace::{NewTake, Placing, package_dir_in};
use super::super::{App, package_doc};
use super::open::leaf;
use super::save::Saved;
use super::{Around, PARTS, Takes};

/// Where [`PARTS`]' sounds are in a track: as it usually goes, and the
/// alternate.
const PIECES: [[usize; 3]; 2] = [[0, 1, 2], [3, 4, 6]];
const WAY_OUT: usize = 5;
/// What the sound a segment of a track plays is called when it is made here.
const CALLED: [&str; 7] = ["start", "loop", "end", "alternate_start", "alternate_loop", "alternate_out", "alternate_end"];
/// How long what goes round takes to fade when it is stopped, seconds: long
/// enough that the cut is not heard as a click.
const FADE_OUT: f64 = 0.2;
/// How often a new detail is heard, seconds.
const EVERY: [f64; 2] = [5.0, 15.0];
/// The bits of a detail's flags that say when it is heard: only outside the
/// alternate, and only in it.
const WHEN: u32 = 3;

/// A place for a sound in a looping sound.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Slot {
    /// A track's, by the engine's segment.
    Piece { track: usize, segment: usize },
    Detail(usize),
}

impl Slot {
    /// The places of what `into` says, [`PARTS`]' when it goes round and else
    /// the one.
    fn of(into: Looping) -> Vec<Slot> {
        let track = into.track;
        match into.detail {
            Some(n) => vec![Slot::Detail(n)],
            None if into.way_out => vec![Slot::Piece { track, segment: WAY_OUT }],
            None => PIECES[usize::from(into.alternate)].map(|segment| Slot::Piece { track, segment }).to_vec(),
        }
    }

    /// The one of them that says how many takes there are: the loop, when it
    /// goes round.
    fn main(into: Looping) -> Slot {
        let all = Slot::of(into);
        all[all.len() / 2]
    }

    fn field(self) -> String {
        match self {
            Slot::Piece { track, segment } => format!("{TRACKS}[{track}].{}", SOUNDS[segment]),
            Slot::Detail(n) => format!("{DETAILS}[{n}].sound"),
        }
    }

    /// The path of the sound that is made for it in looping sound `tag`. The
    /// game's own are all in `sound`, and a new one is not there.
    fn path(self, tag: &str) -> String {
        let tag = match tag.strip_prefix("sound\\") {
            Some(rest) => format!("sounds\\{rest}"),
            None => tag.to_owned(),
        };
        match self {
            Slot::Piece { track: 0, segment } => format!("{tag}_{}", CALLED[segment]),
            Slot::Piece { track, segment } => format!("{tag}_track{}_{}", track + 1, CALLED[segment]),
            Slot::Detail(n) => format!("{tag}_detail{}", n + 1),
        }
    }

    /// Its sound in `level`'s looping sound.
    fn sound(self, level: &lsnd::Looping) -> Option<TagId> {
        let sound = match self {
            Slot::Piece { track, segment } => level.tracks.get(track)?.pieces[segment],
            Slot::Detail(n) => level.details.get(n)?.sound,
        };
        (sound != TagId::NULL).then_some(sound)
    }
}

/// What plays in a place.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Has {
    None,
    /// A sound of the open level.
    Level(TagId),
    /// The path of one of the package's own.
    Own(String),
}

/// A looping sound as it is once a package is built.
struct Held {
    /// It as the open level has it.
    level: Option<lsnd::Looping>,
    /// The file of one of the package's own.
    source: String,
    /// What the package says of it.
    file: LoopFile,
}

impl Held {
    fn level_rows(&self, list: &str) -> usize {
        let Some(level) = &self.level else { return 0 };
        if list == TRACKS { level.tracks.len() } else { level.details.len() }
    }

    fn rows(&self, list: &str) -> usize {
        self.level_rows(list) + self.file.rows(list)
    }

    /// Whether what `into` says can be taken out of it: any but a track of
    /// the level's own, or the only one.
    fn lets_go(&self, into: Looping) -> bool {
        let track = into.goes_round() && !into.alternate;
        !track || (into.track >= self.level_rows(TRACKS) && self.rows(TRACKS) > 1)
    }

    /// Gives it a row `n` in `list`. Whether it had none.
    fn give(&mut self, list: &str, n: usize) -> bool {
        let new = n >= self.rows(list);
        self.file.grow(list, (n + 1).saturating_sub(self.level_rows(list)));
        new
    }

    /// How often detail `n` is heard, and when.
    fn heard(&self, n: usize) -> ([f64; 2], When, u32) {
        let own = self.level.as_ref().and_then(|l| l.details.get(n));
        let every = self.file.pair(&format!("{DETAILS}[{n}].random_period_bounds"));
        let flags = self.file.get(&format!("{DETAILS}[{n}].flags")).and_then(|v| v.as_u64()).map(|v| v as u32);
        let flags = flags.or(own.map(|d| d.flags)).unwrap_or(0);
        let when = match flags & WHEN {
            1 => When::Usual,
            2 => When::Alternate,
            _ => When::Always,
        };
        (every.or(own.map(|d| d.period.map(f64::from))).unwrap_or(EVERY), when, flags)
    }
}

/// The label of the patches of the level's looping sound `tag` that a save
/// here makes.
fn label_of(tag: &str) -> String {
    format!("Sounds of {tag}")
}

impl App {
    /// Looping sound `path` as it is once `package` is built. One that
    /// neither has yet is empty.
    fn loop_held(&self, package: &str, path: &str) -> Result<Held, String> {
        if let Some(tag) = self.loop_tag(path) {
            let level = Some(lsnd::read(self.shown_tags(), tag)?);
            let whole = super::super::edit_lines::tag_ref(self.shown_tags(), tag).ok_or("the looping sound has no path in this level")?;
            let label = label_of(&whole);
            let mut file = LoopFile::default();
            for p in self.patches_read(package)?.iter().filter(|p| p.tag == whole) {
                if p.label.as_deref() != Some(label.as_str()) {
                    if p.block.is_empty() {
                        continue;
                    }
                    // Which row is which would be a guess.
                    return Err(format!("{package} has another change of the rows of {whole}, patch {}: revert that first", p.id));
                }
                for line in &p.block {
                    file.grow(&line.path, file.rows(&line.path) + 1);
                }
                for line in &p.set {
                    file.put(&line.path, line.value.clone());
                }
            }
            return Ok(Held { level, source: String::new(), file });
        }
        let (dir, tags) = package_doc::tag_sources(&self.data_root(), package, Kind::Tag).map_err(|e| e.to_string())?;
        let own = tags.into_iter().find(|(tag, source)| tag.eq_ignore_ascii_case(path) && source.ends_with(EXTENSION));
        let Some((_, source)) = own else {
            let hash = content_hash::Sha256::of(path.to_ascii_lowercase().as_bytes()).to_string();
            let stem = ::workspace::importer::file_stem(path, "sound");
            return Ok(Held { level: None, source: format!("sounds/{stem}-{}{EXTENSION}", &hash[..16]), file: LoopFile::default() });
        };
        let file = dir.join(&source);
        let said = |e: String| format!("{}: {e}", file.display());
        let text = hostfs::read_to_string(&file).map_err(|e| said(e.to_string()))?;
        Ok(Held { level: None, source, file: LoopFile::parse(&text).map_err(said)? })
    }

    /// Writes what `held` has the package say of looping sound `path`.
    fn loop_write(&mut self, package: &str, path: &str, held: &Held) -> Result<(), String> {
        let Some(tag) = self.loop_tag(path) else {
            let text = held.file.text()?;
            return package_doc::put_after_sounds(&self.data_root(), package, &held.source, path, &text).map_err(|e| e.to_string());
        };
        let whole = super::super::edit_lines::tag_ref(self.shown_tags(), tag).ok_or("the looping sound has no path in this level")?;
        let (label, maps) = (label_of(&whole), self.default_maps(&whole));
        let mut rows = Vec::new();
        for list in [TRACKS, DETAILS] {
            let row = BlockLine { path: list.to_owned(), op: Op::Add, like: None, index: None, to: None };
            rows.extend(std::iter::repeat_n(row, held.file.rows(list)));
        }
        let set: Vec<SetLine> = held.file.fields().map(|(path, value)| SetLine { path: path.to_owned(), from: None, value: value.clone() }).collect();
        self.patches_edit(package, |list| {
            list.retain(|p| p.tag != whole || p.label.as_deref() != Some(label.as_str()));
            // The rows first: the fields are of them too.
            for (block, set) in [(rows, Vec::new()), (Vec::new(), set)] {
                if block.is_empty() && set.is_empty() {
                    continue;
                }
                let id = patches::next_id(list);
                list.push(Patch { id, label: Some(label.clone()), tag: whole.clone(), maps: maps.clone(), on: true, block, set, raw: None, new: None, take: None });
            }
            Ok(())
        })
        .map(drop)
    }

    /// What plays in `slot`.
    fn loop_has(&self, held: &Held, slot: Slot) -> Has {
        let field = slot.field();
        if held.file.get(&field).is_none() {
            return held.level.as_ref().and_then(|l| slot.sound(l)).map_or(Has::None, Has::Level);
        }
        match held.file.sound(&field) {
            None => Has::None,
            Some(path) => match sound_named(self.shown_tags(), path) {
                Some(tag) => Has::Level(tag),
                None => Has::Own(path.to_owned()),
            },
        }
    }

    /// The path that a new sound of `held` goes by: `path`, unless it plays
    /// another by that one, or one with more takes that it no longer plays is
    /// there.
    fn free_path(&self, package: &str, held: &Held, path: String) -> String {
        let named = |n: usize| if n < 2 { path.clone() } else { format!("{path}_{n}") };
        let plays = |p: &str| held.file.fields().any(|(field, _)| held.file.sound(field).is_some_and(|s| s.eq_ignore_ascii_case(p)));
        (1..).map(named).find(|p| !plays(p) && self.new_sound_takes(package, p) < 2).unwrap_or_else(|| named(1))
    }

    /// The sounds that have the take `target` says of a looping sound: its
    /// loop, and the start and the end where they have as many. Of one with
    /// fewer, which take goes with which is not known.
    pub(super) fn loop_sounds(&mut self, package: &str, target: &Target) -> Result<Vec<Has>, String> {
        let into = target.looping.unwrap_or_default();
        let held = self.loop_held(package, &target.tag)?;
        let main = self.loop_has(&held, Slot::main(into));
        let count = self.loop_takes(package, &main)?;
        let mut out = Vec::new();
        for slot in Slot::of(into) {
            let has = self.loop_has(&held, slot);
            if !out.contains(&has) && self.loop_takes(package, &has)? == count && self.loop_own(&has) <= target.permutation {
                out.push(has);
            }
        }
        Ok(out)
    }

    /// How many of its takes were added to none.
    fn loop_own(&mut self, has: &Has) -> usize {
        match has {
            Has::None => 0,
            Has::Level(tag) => self.sound_info(*tag).ok().and_then(|info| info.ranges.first().map(Vec::len)).unwrap_or(0),
            Has::Own(_) => 1,
        }
    }

    /// How many takes there are of it, once `package` is built.
    fn loop_takes(&mut self, package: &str, has: &Has) -> Result<usize, String> {
        match has {
            Has::None => Ok(0),
            Has::Level(tag) => Ok(self.sound_takes_with(*tag, package)?.first().copied().unwrap_or(0)),
            Has::Own(path) => Ok(self.new_sound_takes(package, path)),
        }
    }

    /// The last part of the path of what plays in `slot`, when something does.
    fn loop_name(&self, held: &Held, slot: Slot) -> Option<String> {
        match self.loop_has(held, slot) {
            Has::None => None,
            Has::Level(tag) => self.shown_tags().tag(tag).map(|t| leaf(&t.name).to_owned()),
            Has::Own(path) => Some(leaf(&path).to_owned()),
        }
    }

    /// What of `held` a sound can go into, in words: what it has, and one
    /// more of each.
    fn loop_places(&self, held: &Held) -> Vec<(Looping, String)> {
        let there = |into: Looping| self.loop_has(held, Slot::main(into)) != Has::None;
        let tracks = held.rows(TRACKS);
        let mut out = Vec::new();
        for track in 0..tracks {
            let n = track + 1;
            out.push((Looping::track(track, false), format!("Track {n}")));
            let (alternate, back) = (Looping::track(track, true), Looping::way_out(track));
            if !there(alternate) {
                out.push((alternate, format!("Track {n}, a new alternate")));
                continue;
            }
            out.push((alternate, format!("Track {n}, alternate")));
            let words = if there(back) { "out of the alternate" } else { "a new way out of the alternate" };
            out.push((back, format!("Track {n}, {words}")));
        }
        if tracks == 0 {
            return out;
        }
        if tracks < MOST_TRACKS {
            out.push((Looping::track(tracks, false), "One more track".to_owned()));
        }
        let mut free = None;
        for n in 0..held.rows(DETAILS) {
            match self.loop_name(held, Slot::Detail(n)) {
                Some(name) => out.push((Looping::detail(n), format!("Now and then: {name}"))),
                None => free = free.or(Some(n)),
            }
        }
        out.push((Looping::detail(free.unwrap_or(held.rows(DETAILS))), "One more now and then".to_owned()));
        out
    }

    /// Whether `held` has a place for what `into` says.
    fn loop_room(&self, held: &Held, into: Looping) -> Result<(), String> {
        let (tracks, details) = (held.rows(TRACKS), held.rows(DETAILS));
        if let Some(n) = into.detail {
            return match n {
                _ if tracks == 0 => Err("the looping sound is new: a track of it is saved first".into()),
                n if n > details => Err(format!("detail {}: the looping sound has {details}, so {} is the next", n + 1, details + 1)),
                _ => Ok(()),
            };
        }
        let (n, there) = (into.track + 1, |of: Looping| self.loop_has(held, Slot::main(of)) != Has::None);
        if into.track >= MOST_TRACKS {
            return Err(format!("track {n}: the game plays {MOST_TRACKS} of a looping sound"));
        }
        if into.track > tracks {
            return Err(format!("track {n}: the looping sound has {tracks}, so {} is the next", tracks + 1));
        }
        if into.alternate && !there(Looping::track(into.track, false)) {
            return Err(format!("track {n} is new: what it usually plays is saved first, then its alternate"));
        }
        if into.way_out && !there(Looping::track(into.track, true)) {
            return Err(format!("track {n} has no alternate to have a way out of: that is saved first"));
        }
        Ok(())
    }

    /// The takes of what `target` says of a looping sound, and what else of
    /// it a sound can go into, once `package` is built.
    pub(super) fn mix_loop_takes(&mut self, package: &str, target: &Target) -> Result<Takes, String> {
        let into = target.looping.unwrap_or_default();
        let held = self.loop_held(package, &target.tag)?;
        let has = self.loop_has(&held, Slot::main(into));
        // A new one is not heard as the one that was there before it.
        let (every, when) = match into.detail.filter(|_| has != Has::None) {
            Some(n) => {
                let (every, when, _) = held.heard(n);
                (every, when)
            }
            None => (EVERY, When::Always),
        };
        Ok(Takes {
            count: self.loop_takes(package, &has)?,
            own: self.loop_own(&has),
            part: has != Has::None && held.lets_go(into),
            adds: true,
            saved: self.loop_saved_in(package, target),
            places: self.loop_places(&held),
            every,
            when,
        })
    }

    /// Opens what `into` says of the looping sound `path`, one of the
    /// package's own that Studio saves to, in front.
    pub fn mix_open_new_loop(&mut self, path: &str, into: Looping, take: usize) -> Result<u64, String> {
        let path = path.replace('/', "\\");
        let target = Target { looping: Some(into), permutation: take, ..Target::new(&path) };
        let saved = self.loop_saved(&target).ok_or_else(|| {
            format!("the open level has no looping sound {path}, and {} has nothing saved of it there", self.patch_package(None))
        })?;
        self.mix_open(&saved)
    }

    /// Saves sound `id` into a looping sound.
    pub(super) fn mix_save_loop(&mut self, id: u64, target: &Target, package: Option<&str>) -> Result<Saved, String> {
        let into = target.looping.unwrap_or_default();
        let in_level = self.has_loop(&target.tag);
        if !in_level && let Some(maps) = self.mix_elsewhere(LSND, &target.tag) {
            return Err(format!("{} is a looping sound of {maps}: open that level to save over it", target.tag));
        }
        #[cfg(not(feature = "native"))]
        self.loop_whole(target)?;
        let (waves, none, duration_ms, clipped) = if into.goes_round() {
            let Around { parts, none } = self.loop_around(id)?;
            let made = self.mixes.get_mut(id)?.parts().ok_or("the loop could not be made")?;
            (parts.to_vec(), Some(none), made.body.duration_ms(), made.clipped)
        } else {
            let mix = self.mixes.get_mut(id)?;
            // A copy, so what plays goes on.
            let mixer = mix.mixer().map(|m| m.clone()).ok_or("its sounds are still being read")?;
            let made = mixdown_of(&mixer, None, &mix.output())?;
            let ms = made.wave.duration_ms();
            (vec![Some(made.wave)], None, ms, made.clipped)
        };
        let package = self.save_package(package)?;
        let mut held = self.loop_held(&package, &target.tag)?;
        let was = held.file.clone();
        self.loop_room(&held, into)?;
        let take = target.permutation;
        let main = self.loop_has(&held, Slot::main(into));
        let count = self.loop_takes(&package, &main)?;
        if take > count {
            return Err(match count {
                0 => "it is new there: its first take is saved first".to_owned(),
                _ => format!("the looping sound has {count} takes of it: this is one of them, or take {}", count + 1),
            });
        }
        // Everything is looked at before the first part is written.
        let mut goes: Vec<(Slot, Has, usize, Wave)> = Vec::new();
        for (n, (slot, wave)) in Slot::of(into).into_iter().zip(waves).enumerate() {
            let had = self.loop_has(&held, slot);
            let to = match &had {
                Has::None => Has::Own(self.free_path(&package, &held, slot.path(&target.tag))),
                had => had.clone(),
            };
            let takes = self.loop_takes(&package, &to)?;
            // A start or an end may have fewer takes than the loop: it is
            // given one with a new take of the loop, and else has its first.
            let at = match take < takes {
                true => take,
                false if take == count => takes,
                false => 0,
            };
            let others = takes - usize::from(at < takes);
            let wave = match (wave, &had, &none) {
                (Some(wave), ..) => wave,
                (None, Has::None, _) => continue,
                (None, Has::Own(_), _) if others == 0 => {
                    held.file.leave(&slot.field());
                    continue;
                }
                (None, _, Some(none)) => none.clone(),
                (None, _, None) => continue,
            };
            if let Has::Own(path) = &to
                && sound_named(self.shown_tags(), path).is_some()
            {
                return Err(format!("the level has a sound called {path}, which would be made here: give the looping sound another path"));
            }
            if let Some(other) = goes.iter().find(|g| g.1 == to) {
                if other.3 == wave {
                    continue;
                }
                let path = match &to {
                    Has::Level(tag) => self.shown_tags().tag(*tag).map(|t| t.name.clone()).unwrap_or_default(),
                    Has::Own(path) => path.clone(),
                    Has::None => String::new(),
                };
                return Err(format!("the {} and another part are both {path}, so one would be written over the other. Give the track a sound of its own for it on its tag first", PARTS[n].to_lowercase()));
            }
            goes.push((slot, to, at, wave));
        }
        // One that is still on the disc would leave some of the parts written.
        #[cfg(not(feature = "native"))]
        for (_, to, ..) in &goes {
            if let Has::Level(tag) = to {
                self.sound_whole(*tag)?;
            }
        }
        let said = Placing { class: target.class.clone(), distance: target.distance, pitch_cents: target.pitch_cents };
        // A new sound of one of the level's is as the others of it are.
        let like = match &held.level {
            Some(level) => level.tracks.iter().flat_map(|t| t.pieces).find(|&s| s != TagId::NULL),
            None => None,
        };
        let like = match like {
            Some(tag) => self.placing_of(tag)?,
            None => Placing::default(),
        };
        for (slot, to, at, wave) in goes {
            match to {
                Has::Level(tag) => {
                    // The parts of a track keep what they are heard as.
                    let placing = (!into.goes_round()).then(|| said.clone());
                    self.sound_replace_with(tag, 0, at, NewTake { wave, edits: Vec::new(), placing }, Some(&package))?;
                }
                Has::Own(path) => {
                    let to = Target { permutation: at, ..Target::new(&path) };
                    let placing = if at == 0 { said.clone().over(like.clone()) } else { said.clone() };
                    self.mix_put(&to, placing, &wave.to_wav(), Some(&package))?;
                    held.file.put_sound(&slot.field(), &path);
                }
                Has::None => {}
            }
        }
        match into.detail {
            Some(n) => {
                held.give(DETAILS, n);
                let new = main == Has::None;
                let ([every, flags], (_, _, was)) = (["random_period_bounds", "flags"].map(|f| format!("{DETAILS}[{n}].{f}")), held.heard(n));
                if let Some(set) = target.every.or(new.then_some(EVERY)) {
                    held.file.put(&every, set.to_vec());
                }
                if let Some(when) = target.when.or(new.then_some(When::Always)) {
                    let bits = match when {
                        When::Always => 0,
                        When::Usual => 1,
                        When::Alternate => 2,
                    };
                    held.file.put(&flags, was & !WHEN | bits);
                }
            }
            None if held.give(TRACKS, into.track) => held.file.put(&format!("{TRACKS}[{}].fade_out", into.track), FADE_OUT),
            None => {}
        }
        if !in_level && into.goes_round()
            && let Some(reach) = self.mix_reach(id)
        {
            held.file.put("distance_bounds", reach.to_vec());
        }
        // Written again whenever there is something to say: what it says is
        // after the sounds it names.
        if !in_level || [&was, &held.file].into_iter().any(|f| *f != LoopFile::default()) {
            self.loop_write(&package, &target.tag, &held)?;
        }
        let dir = package_dir_in(&self.data_root(), &package)?;
        let path: PathBuf = dir.join(Self::loop_file(target));
        self.mix_write(id, &package, &dir, &path)?;
        self.mix_written(id, &package, &path)?;
        Ok(Saved { package, tag: target.tag.clone(), path, duration_ms, clipped })
    }

    /// Whether the sounds of the level that a save as `target` copies are read
    /// from the disc, those a new one is made alike too.
    #[cfg(not(feature = "native"))]
    fn loop_whole(&mut self, target: &Target) -> Result<(), String> {
        let Some(tag) = self.loop_tag(&target.tag) else { return Ok(()) };
        let level = lsnd::read(self.shown_tags(), tag)?;
        for slot in Slot::of(target.looping.unwrap_or_default()) {
            if let Some(sound) = slot.sound(&level) {
                self.sound_whole(sound)?;
            }
        }
        let like = level.tracks.iter().flat_map(|t| t.pieces).find(|&s| s != TagId::NULL);
        like.map_or(Ok(()), |like| self.sound_info(like).map(drop).map_err(|e| e.to_string()))
    }

    /// How the level's sound `tag` is heard, as a new one is to be.
    fn placing_of(&mut self, tag: TagId) -> Result<Placing, String> {
        let info = self.sound_info(tag).map_err(|e| e.to_string())?;
        let reach = super::play::own_reach(&info).filter(|[near, far]| near < far);
        Ok(Placing { class: ::workspace::import::class_name(info.class).map(str::to_owned), distance: reach, pitch_cents: None })
    }

    /// Takes what sound `id` goes into out of its looping sound: a detail, the
    /// way out of an alternate, an alternate with its way out, or a track that
    /// the package added with all of its. The sounds themselves stay, and `id`
    /// goes nowhere. The tracks after one are called one less.
    pub fn mix_loop_out(&mut self, id: u64) -> Result<(), String> {
        let mix = self.mixes.get(id)?;
        let named = mix.package.clone();
        let target = mix.project().target.clone().ok_or("it goes into no sound")?;
        let into = target.looping.ok_or("it goes into no looping sound")?;
        let package = self.save_package(named.as_deref())?;
        let mut held = self.loop_held(&package, &target.tag)?;
        if self.loop_has(&held, Slot::main(into)) == Has::None {
            return Err("the looping sound has nothing there yet".into());
        }
        let (n, rows) = (into.track, held.level_rows(TRACKS));
        if !held.lets_go(into) {
            return Err(match n < rows {
                true => format!("track {} is the level's own, and only one that was added is taken out", n + 1),
                false => "it is the looping sound's only track".to_owned(),
            });
        }
        let (track, alternate) = (into.goes_round() && !into.alternate, into.goes_round() && into.alternate);
        if track {
            held.file.take_row(TRACKS, rows, n);
        } else {
            let back = alternate.then_some(Slot::Piece { track: n, segment: WAY_OUT });
            for slot in Slot::of(into).into_iter().chain(back) {
                if self.loop_has(&held, slot) != Has::None {
                    held.file.put_none(&slot.field());
                }
            }
        }
        self.loop_write(&package, &target.tag, &held)?;
        self.packages_changed();
        let now = |target_now: &mut Option<Target>| {
            let Some(goes) = target_now.as_mut().filter(|t| t.tag.eq_ignore_ascii_case(&target.tag)) else { return };
            let Some(l) = goes.looping.as_mut() else { return };
            let of_track = l.detail.is_none() && l.track == n;
            let gone = match (track, alternate) {
                (true, _) => of_track,
                (_, true) => of_track && l.alternate,
                _ => *l == into,
            };
            if gone {
                *target_now = None;
            } else if track && l.detail.is_none() && l.track > n {
                l.track -= 1;
            }
        };
        self.mix_moved(&package, Vec::new(), &now, &|goes, _| Self::loop_stem(goes))
    }
}
