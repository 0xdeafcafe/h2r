//! A sound's files: the documents saved in packages, the sounds beside them,
//! and the WAV and FLAC files of the person's own. A file is read once and
//! never written: the document keeps a copy of what it plays, beside its
//! `.mix.yaml` once that is saved. In the browser the packages are the page's
//! own files, and a file of the visitor's comes by the page's picker
//! (`app/browser/mix_files.rs`).
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sound_edit::{Loading, Pool, Project, Target, Wave};

use hostfs::PathExt;

use super::super::shell::Doc;
use super::super::into_package::words;
use super::super::{Action, App};
use super::open::stem;
use super::{Goes, MixAction, MixInput};

/// What a document's file ends in.
pub(super) const MIX: &str = ".mix.yaml";

/// The document saved beside the sound `wav`.
pub(super) fn mix_beside(wav: &Path) -> PathBuf {
    wav.with_extension("mix.yaml")
}

/// Whether the package's sound at `wav` was made on the Sound screen.
pub fn is_made(wav: &Path) -> bool {
    mix_beside(wav).fs_is_file()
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
    let bytes = hostfs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Wave::import(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Opens a WAV, a FLAC or a saved document, in front. One that is open
    /// comes to the front.
    pub fn mix_open(&mut self, path: &Path) -> Result<u64, String> {
        if let Some(open) = self.mixes.all().iter().find(|m| m.path.as_deref() == Some(path)).map(|m| m.id) {
            self.show_mix(open);
            return Ok(open);
        }
        let id = if is_mix(path) {
            self.mix_load(path)?
        } else {
            let id = self.mix_of(&stem(path), read(path)?, &[], None)?;
            self.mixes.get_mut(id)?.opened_from = Some(MixInput::File(path.to_owned()));
            id
        };
        self.show_mix(id);
        Ok(id)
    }

    fn mix_load(&mut self, path: &Path) -> Result<u64, String> {
        let said = |e: String| format!("{}: {e}", path.display());
        let text = hostfs::read_to_string(path).map_err(|e| said(e.to_string()))?;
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

    /// Opens the sound `source` of `package`, in front: the document beside
    /// it, when it was made from one.
    pub fn mix_open_item(&mut self, package: &str, source: &str) -> Result<u64, String> {
        let input = MixInput::Package { id: package.to_owned(), path: source.to_owned() };
        if let Some(id) = self.mixes.all().iter()
            .find(|mix| mix.opened_from.as_ref() == Some(&input))
            .map(|mix| mix.id)
        {
            self.show_mix(id);
            return Ok(id);
        }
        let dir = super::super::sound_replace::package_dir_in(&self.data_root(), package)?;
        let saved = mix_beside(&dir.join(source));
        let id = if saved.fs_is_file() {
            self.mix_open(&saved)?
        } else {
            let data = self.data_root();
            let wave = super::super::sound_edit::open(&data, package, source).and_then(|sound| sound.rendered(None, None)).map_err(words)?;
            let tag = super::super::package_doc::item_tag(&data, package, source);
            let target = tag.map(|t| Target::new(t.strip_prefix("snd!:").unwrap_or(&t)));
            let id = self.mix_of(&stem(Path::new(source)), wave, &[], target)?;
            self.show_mix(id);
            id
        };
        let mix = self.mixes.get_mut(id)?;
        mix.package = Some(package.to_owned());
        mix.opened_from = Some(input);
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
}
