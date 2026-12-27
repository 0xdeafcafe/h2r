//! Opening a sound on the Sound screen, and bringing more sound into it.
//! A file is read once and never written: the document keeps a copy of what
//! it plays, beside its `.mix.yaml` once that is saved.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use map::TagId;
use sound_edit::{Edit as FileEdit, Loading, Pool, Project, Target, Wave};

use super::super::shell::Doc;
use super::super::{Action, App};
use super::super::lipsync::wave_of;
use super::super::music::sound_named;
use super::{Goes, Mix, MixAction, RATE};

/// What a document's file ends in.
const MIX: &str = ".mix.yaml";

/// The document saved beside the sound `wav`.
pub(super) fn mix_beside(wav: &Path) -> PathBuf {
    wav.with_extension("mix.yaml")
}

/// Whether the package's sound at `wav` was made on the Sound screen.
pub fn is_made(wav: &Path) -> bool {
    mix_beside(wav).is_file()
}

/// The folder of the files the document at `path` plays.
pub(super) fn parts_of(path: &Path) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!("{}.mix", name.strip_suffix(MIX).unwrap_or(&name)))
}

fn is_mix(path: &Path) -> bool {
    path.to_string_lossy().ends_with(MIX)
}

fn read(path: &Path) -> Result<Wave, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Wave::import(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn stem(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Sound".into())
}

fn leaf(tag: &str) -> &str {
    tag.rsplit('\\').next().unwrap_or(tag)
}

/// A document's name for a sound: its own name and a mark of its samples, so
/// one name is one sound in every document, and a file's name too.
fn key_of(name: &str, wave: &Wave) -> String {
    let mark = content_hash::Sha256::of(&wave.to_wav()).to_string();
    format!("{}-{}", super::super::edit_target::slug_of(name), &mark[..8])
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
                Ok(())
            }
        }
    }
}

impl App {
    /// An empty sound: its number.
    pub fn mix_new(&mut self) -> u64 {
        let mix = self.mixes.add("New sound", Project::new(RATE), Pool::new());
        // An empty document always plays.
        let _ = mix.settle();
        mix.revision = 0;
        mix.id
    }

    /// Opens a WAV, a FLAC or a saved document, in front. One that is open
    /// comes to the front.
    pub fn mix_open(&mut self, path: &Path) -> Result<u64, String> {
        if let Some(open) = self.mixes.all().iter().find(|m| m.path.as_deref() == Some(path)).map(|m| m.id) {
            self.show_mix(open);
            return Ok(open);
        }
        let id = if is_mix(path) { self.mix_load(path)? } else { self.mix_of(&stem(path), read(path)?, &[], None)? };
        self.show_mix(id);
        Ok(id)
    }

    fn mix_load(&mut self, path: &Path) -> Result<u64, String> {
        let said = |e: String| format!("{}: {e}", path.display());
        let text = std::fs::read_to_string(path).map_err(|e| said(e.to_string()))?;
        let project = Project::from_yaml(&text).map_err(said)?;
        let parts = parts_of(path);
        let mut arriving = Vec::new();
        let mut waves = std::collections::BTreeMap::new();
        for key in project.used_sources() {
            let file = project.sources.get(key).map(|s| s.file.as_str()).unwrap_or_default();
            // A document from elsewhere reads nothing outside its folder.
            if file.is_empty() || file.contains(['/', '\\']) || file.contains("..") {
                return Err(said(format!("{file:?} is not the name of a file beside it")));
            }
            let wave = read(&parts.join(file))?;
            waves.insert(key.to_owned(), Arc::new(wave.clone()));
            arriving.push((Loading::load(&project, key, wave).map_err(said)?, Goes::Source));
        }
        let name = path.file_name().map(|n| n.to_string_lossy().trim_end_matches(MIX).to_owned()).unwrap_or_default();
        let mix = self.mixes.add(&name, project, Pool::new());
        mix.path = Some(path.to_owned());
        mix.waves = waves;
        mix.arriving = arriving;
        mix.settle()?;
        Ok(mix.id)
    }

    /// `wave` as a document of one clip on one track, at its own rate.
    fn mix_of(&mut self, name: &str, wave: Wave, edits: &[FileEdit], target: Option<Target>) -> Result<u64, String> {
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
        if let Some(saved) = self.mix_saved(&whole, permutation) {
            return self.mix_open(&saved);
        }
        let clip = self.sound_clip(tag, range, permutation).map_err(|e| e.to_string())?;
        let id = self.mix_of(leaf(&path), wave_of(&clip), &[], Some(target))?;
        self.show_mix(id);
        Ok(id)
    }

    /// Opens the sound `source` of `package`, in front: the document beside
    /// it, when it was made from one.
    pub fn mix_open_item(&mut self, package: &str, source: &str) -> Result<u64, String> {
        let dir = super::super::sound_replace::package_dir_in(&self.data_root(), package)?;
        let saved = mix_beside(&dir.join(source));
        let id = if saved.is_file() {
            self.mix_open(&saved)?
        } else {
            let clip = self.sound_draft_clip(package, source, None).map_err(|e| e.to_string())?;
            let tag = super::super::package_doc::item_tag(&self.data_root(), package, source);
            let target = tag.map(|t| Target::new(t.strip_prefix("snd!:").unwrap_or(&t)));
            let id = self.mix_of(&stem(Path::new(source)), wave_of(&clip), &[], target)?;
            self.show_mix(id);
            id
        };
        self.mixes.get_mut(id)?.package = Some(package.to_owned());
        Ok(id)
    }

    /// Brings a WAV or a FLAC into sound `id`.
    pub fn mix_import(&mut self, id: u64, file: &Path, track: Option<u64>, at: u64) -> Result<(), String> {
        let wave = read(file)?;
        self.mixes.get_mut(id)?.bring(&stem(file), wave, track, at)
    }

    /// What a file dropped on the window does while a sound is in front: a
    /// WAV or a FLAC goes in at the playhead, on a track of its own.
    pub fn mix_file_drop(&self, file: &Path) -> Option<Action> {
        let Some(Doc::Sound(id)) = self.front_doc() else { return None };
        let sound = file.extension().is_some_and(|e| ["wav", "flac"].iter().any(|s| e.eq_ignore_ascii_case(s)));
        let at = self.mixes.get(id).ok().filter(|_| sound)?.head;
        Some(Action::Mix(MixAction::Import { mix: id, file: file.to_owned(), track: None, at }))
    }

    /// Brings the first take of the open level's sound `path` into sound
    /// `id`.
    pub fn mix_take(&mut self, id: u64, path: &str, track: Option<u64>, at: u64) -> Result<(), String> {
        let tag = sound_named(self.shown_tags(), path).ok_or_else(|| format!("the open level has no sound {path}"))?;
        let clip = self.sound_clip(tag, 0, 0).map_err(|e| e.to_string())?;
        self.mixes.get_mut(id)?.bring(leaf(path), wave_of(&clip), track, at)
    }
}
