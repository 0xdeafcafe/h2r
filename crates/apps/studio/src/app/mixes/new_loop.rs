//! A looping sound of a package's own. A document with its loop marked is
//! saved as up to three sounds, its start, its loop and its end
//! (`mix_put`), and the looping sound that plays them, a file that says what
//! its fields are (`workspace::loop_file`):
//!
//! ```text
//! sounds/<name>-<hash>.wav         a part, and another for each
//! sounds/<name>-<hash>.lsnd.yaml   the looping sound
//! sources/music/<its path>/        the documents, as of one of the level's
//! ```
//!
//! It has up to three tracks, which the game plays at once, and each may have
//! an alternate. A document is one of those.
use std::path::PathBuf;

use ::workspace::loop_file::{EXTENSION, LoopFile, MOST_TRACKS, SOUNDS, TRACKS};
use content::package::Kind;
use sound_edit::{Looping, Target};

use super::super::audition::sound_named;
use super::super::music::LSND;
use super::super::sound_replace::{Placing, package_dir_in};
use super::super::{App, package_doc};
use super::save::Saved;
use super::{Around, PARTS};

/// Where [`PARTS`]' sounds are in a track: as it usually goes, and the
/// alternate.
const PIECES: [[usize; 3]; 2] = [[0, 1, 2], [3, 4, 6]];
/// How long what goes round takes to fade when it is stopped, seconds: long
/// enough that the cut is not heard as a click.
const FADE_OUT: f64 = 0.2;

/// The field that names part `part` of what `into` says.
fn field(into: Looping, part: usize) -> String {
    format!("tracks[{}].{}", into.track, SOUNDS[PIECES[usize::from(into.alternate)][part]])
}

/// The path of the sound that part `part` of looping sound `tag` is made as.
fn sound_path(tag: &str, into: Looping, part: usize) -> String {
    let track = if into.track > 0 { format!("_track{}", into.track + 1) } else { String::new() };
    let alternate = if into.alternate { "_alternate" } else { "" };
    format!("{tag}{track}{alternate}_{}", PARTS[part].to_lowercase())
}

/// What `file` can be opened or given more as, in the order of its tracks.
fn places(file: &LoopFile) -> Vec<(Looping, String)> {
    let tracks = file.rows(TRACKS);
    let mut out = Vec::new();
    for track in 0..tracks {
        out.push((Looping { track, alternate: false }, format!("{}", track + 1)));
        let into = Looping { track, alternate: true };
        let words = if file.sound(&field(into, 1)).is_some() { "alternate" } else { "a new alternate" };
        out.push((into, format!("{}, {words}", track + 1)));
    }
    if (1..MOST_TRACKS).contains(&tracks) {
        out.push((Looping { track: tracks, alternate: false }, "One more".to_owned()));
    }
    out
}

/// Whether `file` has a place for what `into` says.
fn has_room(file: &LoopFile, into: Looping) -> Result<(), String> {
    let tracks = file.rows(TRACKS);
    if into.track >= MOST_TRACKS {
        return Err(format!("track {}: the game plays {MOST_TRACKS} of a looping sound", into.track + 1));
    }
    if into.track > tracks {
        return Err(format!("track {}: the looping sound has {tracks}, so {} is the next", into.track + 1, tracks + 1));
    }
    if into.alternate && file.sound(&field(Looping { alternate: false, ..into }, 1)).is_none() {
        return Err(format!("track {} is new: what it usually plays is saved first, then its alternate", into.track + 1));
    }
    Ok(())
}

impl App {
    /// The looping sound of `package`'s own that is called `path`, with its
    /// source, if it has one.
    fn new_loop(&self, package: &str, path: &str) -> Result<Option<(String, LoopFile)>, String> {
        let (dir, tags) = package_doc::tag_sources(&self.data_root(), package, Kind::Tag).map_err(|e| e.to_string())?;
        let Some((_, source)) = tags.into_iter().find(|(tag, source)| tag.eq_ignore_ascii_case(path) && source.ends_with(EXTENSION)) else {
            return Ok(None);
        };
        let file = dir.join(&source);
        let said = |e: String| format!("{}: {e}", file.display());
        let text = std::fs::read_to_string(&file).map_err(|e| said(e.to_string()))?;
        Ok(Some((source, LoopFile::parse(&text).map_err(said)?)))
    }

    /// What `package` has of the looping sound of its own that `target` says:
    /// how many takes its loop has there, and what else it can go into.
    pub(super) fn new_loop_takes(&self, package: &str, target: &Target) -> (usize, Vec<(Looping, String)>) {
        let Ok(Some((_, file))) = self.new_loop(package, &target.tag) else { return (0, Vec::new()) };
        let body = file.sound(&field(target.looping.unwrap_or_default(), 1));
        let takes = body.map_or(0, |path| self.new_sound_takes(package, path));
        (takes, places(&file))
    }

    /// Opens what `into` says of the looping sound `path`, one of the
    /// package's own that Studio saves to, in front.
    pub fn mix_open_new_loop(&mut self, path: &str, into: Looping, take: usize) -> Result<u64, String> {
        let path = path.replace('/', "\\");
        let target = Target { looping: Some(into), permutation: take, ..Target::new(&path) };
        let saved = self.loop_saved(&target).ok_or_else(|| {
            format!("the open level has no looping sound {path}, and {} has no tracks of it", self.patch_package(None))
        })?;
        self.mix_open(&saved)
    }

    /// Saves sound `id` as a looping sound of the package's own.
    pub(super) fn mix_save_new_loop(&mut self, id: u64, target: &Target, package: Option<&str>) -> Result<Saved, String> {
        if let Some(maps) = self.mix_elsewhere(LSND, &target.tag) {
            return Err(format!("{} is a looping sound of {maps}: open that level to save over it", target.tag));
        }
        let into = target.looping.unwrap_or_default();
        let Around { parts, none } = self.loop_around(id)?;
        let made = self.mixes.get_mut(id)?.parts().ok_or("the loop could not be made")?;
        let package = self.save_package(package)?;
        let (source, mut file) = match self.new_loop(&package, &target.tag)? {
            Some(had) => had,
            None => {
                let hash = content_hash::Sha256::of(target.tag.to_ascii_lowercase().as_bytes()).to_string();
                let stem = super::super::sound_import::file_stem(&target.tag, "sound");
                (format!("sounds/{stem}-{}{EXTENSION}", &hash[..16]), LoopFile::default())
            }
        };
        has_room(&file, into)?;
        // Everything is looked at before the first part is written.
        let mut goes = Vec::new();
        for (part, wave) in parts.into_iter().enumerate() {
            let field = field(into, part);
            let had = file.sound(&field).map(str::to_owned);
            let path = had.clone().unwrap_or_else(|| sound_path(&target.tag, into, part));
            let takes = self.new_sound_takes(&package, &path);
            if part == 1 && target.permutation > takes {
                return Err(match takes {
                    0 => "the looping sound is new: its first take is saved first".to_owned(),
                    _ => format!("its loop has {takes} takes: this is one of them, or take {}", takes + 1),
                });
            }
            // A start or an end may have fewer: it goes with every take.
            let at = target.permutation.min(takes);
            let others = takes - usize::from(at < takes);
            let wave = match wave {
                Some(wave) => wave,
                None if had.is_some() && others > 0 => none.clone(),
                None => {
                    file.leave(&field);
                    continue;
                }
            };
            if sound_named(self.shown_tags(), &path).is_some() {
                return Err(format!("the level has a sound called {path}, which the {} would be: give the looping sound another path", PARTS[part].to_lowercase()));
            }
            goes.push((field, path, at, wave));
        }
        for (field, path, at, wave) in goes {
            let to = Target { permutation: at, ..Target::new(&path) };
            let placing = Placing { class: target.class.clone(), distance: target.distance, pitch_cents: target.pitch_cents };
            self.mix_put(&to, placing, &wave.to_wav(), Some(&package))?;
            file.put_sound(&field, &path);
        }
        file.grow(TRACKS, into.track + 1);
        let fade = format!("tracks[{}].fade_out", into.track);
        if file.get(&fade).is_none() {
            file.put(&fade, FADE_OUT);
        }
        if let Some(reach) = self.mix_reach(id) {
            file.put("distance_bounds", reach.to_vec());
        }
        let data = self.data_root();
        package_doc::put_after_sounds(&data, &package, &source, &target.tag, &file.text()?).map_err(|e| e.to_string())?;
        let dir = package_dir_in(&data, &package)?;
        let path: PathBuf = dir.join(Self::loop_file(target));
        self.mix_write(id, &package, &dir, &path)?;
        self.mix_written(id, &package, &path)?;
        Ok(Saved { package, tag: target.tag.clone(), path, duration_ms: made.body.duration_ms(), clipped: made.clipped })
    }
}
