//! Opening a sound on the Sound screen, and bringing more sound into it.
//! What comes from a file is [`super::files`]'s.
use std::path::Path;
use std::sync::Arc;

use map::TagId;
use sound_edit::{Edit as FileEdit, Loading, Pool, Project, Target, Wave};

use super::super::App;
use super::super::audition::{sound_named, wave_of};
use super::{Goes, Mix, RATE};

/// What a sound from the file `path` is called.
pub(super) fn stem(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Sound".into())
}

pub(super) fn leaf(tag: &str) -> &str {
    tag.rsplit('\\').next().unwrap_or(tag)
}

/// A document's name for a sound: its own name and a mark of its samples, so
/// one name is one sound in every document, and a file's name too.
pub(super) fn key_of(name: &str, wave: &Wave) -> String {
    let mark = content_hash::Sha256::of(&wave.to_wav()).to_string();
    format!("{}-{}", super::super::slug::slug_of(name), &mark[..8])
}

impl Mix {
    /// Puts `wave` on `track` at `at`, or on a track of its own, once it is
    /// read ([`Mix::work`]).
    pub(super) fn bring(&mut self, name: &str, wave: Wave, track: Option<u64>, at: u64) -> Result<(), String> {
        if let Some(track) = track {
            self.project().track(track)?;
        }
        // One that is still empty is made at the rate of what comes first,
        // so a sound of the game's is not converted there and back.
        let fresh = self.project().tracks.is_empty() && self.can() == (false, false) && self.arriving.is_empty();
        if fresh && self.path.is_none() && wave.rate != self.rate() && sound_edit::mixdown::GAME_RATES.contains(&wave.rate) {
            let mut empty = Project::new(wave.rate);
            empty.target = self.project().target.clone();
            self.saved = empty.clone();
            self.history = sound_edit::History::new(empty);
            self.mixer = None;
            self.settle()?;
        }
        let key = key_of(name, &wave);
        let held = Arc::new(wave.clone());
        // Read apart from the document, which may have the sound already.
        let apart = Project::new(self.rate());
        let loading = Loading::add(&apart, &key, &format!("{key}.wav"), wave, &[])?;
        self.waves.insert(key.clone(), held);
        self.arriving.push((loading, Goes::Track { key, track, at, name: name.to_owned() }));
        Ok(())
    }

    /// Takes in a sound that has been read.
    pub(super) fn land(&mut self, loading: Loading, to: Goes) -> Result<(), String> {
        match to {
            Goes::Source => {
                let mut same = self.project().clone();
                loading.finish(&mut same, &mut self.pool)?;
                self.settle()
            }
            Goes::Track { key, track, at, name } => {
                let mut apart = Project::new(self.rate());
                loading.finish(&mut apart, &mut self.pool)?;
                let id = self.step("Import", None, |p| {
                    p.sources.append(&mut apart.sources);
                    // The track may have gone since.
                    let track = match track.filter(|&t| p.track(t).is_ok()) {
                        Some(track) => track,
                        None => p.add_track(&name),
                    };
                    let id = p.insert_clip(track, &key, at)?;
                    p.clip_mut(id)?.name.clone_from(&name);
                    Ok(id)
                })?;
                self.stretch = None;
                self.picked = vec![id];
                self.lane = self.track_of(id);
                Ok(())
            }
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// An empty sound: its number.
    pub fn mix_new(&mut self) -> u64 {
        let mix = self.mixes.add("New sound", Project::new(RATE), Pool::new());
        // An empty document always plays.
        let _ = mix.settle();
        mix.revision = 0;
        mix.id
    }

    /// `wave` as a document of one clip on one track, at its own rate.
    pub(super) fn mix_of(&mut self, name: &str, wave: Wave, edits: &[FileEdit], target: Option<Target>) -> Result<u64, String> {
        // What was done to a file is in the sound that is opened.
        let wave = if edits.is_empty() { wave } else { sound_edit::render(&wave, edits).map_err(|e| e.to_string())? };
        let key = key_of(name, &wave);
        let mut project = Project::new(wave.rate);
        let mut pool = Pool::new();
        pool.add(&mut project, &key, &format!("{key}.wav"), &wave, &[])?;
        let track = project.add_track("Track 1");
        let clip = project.insert_clip(track, &key, 0)?;
        project.clip_mut(clip)?.name = name.to_owned();
        project.target = target;
        project.check()?;
        let mix = self.mixes.add(name, project, pool);
        mix.waves.insert(key, Arc::new(wave));
        mix.settle()?;
        mix.revision = 0;
        Ok(mix.id)
    }

    /// Opens a take of the open level's sound `tag`, in front: the document
    /// it was last made with, when the package has one.
    pub fn mix_open_sound(&mut self, tag: TagId, range: usize, permutation: usize) -> Result<u64, String> {
        let whole = super::super::edit_lines::tag_ref(self.shown_tags(), tag).ok_or("the sound has no path in this level")?;
        let path = whole.split_once(':').map_or(whole.as_str(), |(_, p)| p).to_owned();
        let target = Target { range, permutation, ..Target::new(&path) };
        let same = |t: &Target| t.tag.eq_ignore_ascii_case(&path) && (t.range, t.permutation) == (range, permutation);
        let open = self.mixes.all().iter().find(|m| m.project().target.as_ref().is_some_and(same));
        if let Some(open) = open.map(|m| m.id) {
            self.show_mix(open);
            return Ok(open);
        }
        if let Some(saved) = self.mix_saved(&whole, range, permutation) {
            return self.mix_open(&saved);
        }
        let clip = self.sound_clip(tag, range, permutation).map_err(|e| e.to_string())?;
        let id = self.mix_of(leaf(&path), wave_of(&clip), &[], Some(target))?;
        self.show_mix(id);
        Ok(id)
    }

    /// Brings the first take of the open level's sound `path` into sound
    /// `id`.
    pub fn mix_take(&mut self, id: u64, path: &str, track: Option<u64>, at: u64) -> Result<(), String> {
        let tag = sound_named(self.shown_tags(), path).ok_or_else(|| format!("the open level has no sound {path}"))?;
        let clip = self.sound_clip(tag, 0, 0).map_err(|e| e.to_string())?;
        self.mixes.get_mut(id)?.bring(leaf(path), wave_of(&clip), track, at)
    }
}
