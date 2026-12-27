//! Saving a sound of the Sound screen into a package: the finished take, as
//! the build reads it, and the document and its files beside it.
//!
//! ```text
//! <name>-<take>.wav        the finished take
//! <name>-<take>.mix.yaml   the document
//! <name>-<take>.mix/       the sounds it plays, as they came
//! ```
//!
//! A track of a looping sound the open level has is written over a part at a
//! time, each as below, and its document is `track<n>-<take>.mix.yaml` in
//! `sources/music/<its path>/`.
//!
//! A sound the open level has is written over (`app::sound_replace`), in
//! `sources/sounds/<name>/`. Any other is a sound of the package's own
//! (`package_doc::put_sound`), in `sounds/`.
use std::path::{Path, PathBuf};

use content::package::Kind;
use sound_edit::mixdown::mixdown_of;
use sound_edit::{SoundDoc, Target};
use tags::repo::TagKey;

use super::super::audition::sound_named;
use super::super::music::write_file;
use super::super::sound_replace::{NewTake, Placing};
use super::super::{App, package_doc};
use super::files::{mix_beside, parts_of};

/// What a save wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub package: String,
    /// The game's sound it is.
    pub tag: String,
    /// The document's own file.
    pub path: PathBuf,
    pub duration_ms: u64,
    /// Samples that were too loud for the file, cut to fit.
    pub clipped: usize,
}

impl Saved {
    /// It in a sentence, for the log.
    pub fn line(&self) -> String {
        let loud = match self.clipped {
            0 => String::new(),
            n => format!(". {n} samples were too loud and were cut to fit"),
        };
        format!("saved {} into {}, {:.2} s{loud}", self.tag, self.package, self.duration_ms as f64 / 1000.0)
    }
}

impl App {
    /// The document take `permutation` of sound `tag` was last made with, in
    /// the package Studio saves to.
    pub(super) fn mix_saved(&self, tag: &str, permutation: usize) -> Option<PathBuf> {
        let package = self.patch_package(None);
        let patches = self.patches_read(&package).ok()?;
        let first = patches.iter().filter(|p| p.tag == tag).find_map(|p| p.raw.as_ref())?;
        let stem = first.source.strip_suffix("-0.wav")?;
        let dir = self.data_root().join(::workspace::PACKAGES_DIR).join(&package);
        let path = mix_beside(&dir.join(format!("{stem}-{permutation}.wav")));
        path.is_file().then_some(path)
    }

    /// Where the document of the parts `target` says is kept, in a package.
    fn loop_file(target: &Target) -> String {
        let into = target.looping.unwrap_or_default();
        let which = if into.alternate { "-alternate" } else { "" };
        format!("sources/music/{}/track{}{which}-{}.mix.yaml", target.tag.replace('\\', "/"), into.track, target.permutation)
    }

    /// The document the parts `target` says were last made with, in the
    /// package Studio saves to.
    pub(super) fn loop_saved(&self, target: &Target) -> Option<PathBuf> {
        let package = self.patch_package(None);
        let dir = self.data_root().join(::workspace::PACKAGES_DIR).join(&package);
        let path = dir.join(Self::loop_file(target));
        path.is_file().then_some(path)
    }

    /// Saves sound `id` over the sounds of a looping one: its start, its loop
    /// and its end.
    fn mix_save_loop(&mut self, id: u64, target: &Target, package: Option<&str>) -> Result<Saved, String> {
        let goes = self.loop_goes(id, target)?;
        let parts = self.mixes.get_mut(id)?.parts().ok_or("the loop could not be made")?;
        // What a sound can't have is refused before the first is written.
        let mut takes = Vec::new();
        for (part, sound, _) in &goes {
            self.sound_takes(*sound)?;
            takes.push(self.loop_take(part, *sound, target.permutation)?);
        }
        let package = self.save_package(package)?;
        for ((_, sound, wave), take) in goes.into_iter().zip(takes) {
            self.sound_replace_with(sound, take, NewTake { wave, edits: Vec::new(), placing: None }, Some(&package))?;
        }
        let dir = super::super::sound_replace::package_dir_in(&self.data_root(), &package)?;
        let path = dir.join(Self::loop_file(target));
        self.mix_write(id, &package, &dir, &path)?;
        self.mix_written(id, &package, &path)?;
        Ok(Saved { package, tag: target.tag.clone(), path, duration_ms: parts.body.duration_ms(), clipped: parts.clipped })
    }

    /// Sound `id` is what the document at `path` of `package` has.
    fn mix_written(&mut self, id: u64, package: &str, path: &Path) -> Result<(), String> {
        self.packages_changed();
        let mix = self.mixes.get_mut(id)?;
        mix.saved = mix.project().clone();
        mix.path = Some(path.to_owned());
        mix.package = Some(package.to_owned());
        Ok(())
    }

    /// Saves sound `id` into `package`, or the one it came from, or the one
    /// Studio saves to. One with no sound to go into is a new one, called
    /// what its tab is.
    pub fn mix_save(&mut self, id: u64, package: Option<&str>) -> Result<Saved, String> {
        self.mix_finish(id)?;
        let mix = self.mixes.get_mut(id)?;
        let target = match &mix.project().target {
            Some(target) => target.clone(),
            None => {
                let new = Target::new(&format!("sounds\\{}", super::super::slug::slug_of(&mix.title())));
                mix.step("Goes into", None, |p| {
                    p.target = Some(new.clone());
                    Ok(())
                })?;
                new
            }
        };
        let package = package.map(str::to_owned).or_else(|| mix.package.clone());
        if target.looping.is_some() {
            return self.mix_save_loop(id, &target, package.as_deref());
        }
        let made = {
            // A copy, so what plays goes on.
            let mixer = mix.mixer().map(|m| m.clone()).ok_or("its sounds are still being read")?;
            mixdown_of(&mixer, None, &mix.output())?
        };
        let duration_ms = made.wave.duration_ms();
        let placing = Placing { class: target.class.clone(), distance: target.distance, pitch_cents: target.pitch_cents };
        let (package, wav) = match sound_named(self.shown_tags(), &target.tag) {
            Some(tag) => {
                if target.range != 0 {
                    // Says how many it has.
                    self.sound_takes(tag)?;
                    return Err(format!("the sound has no pitch range {}", target.range + 1));
                }
                let new = NewTake { wave: made.wave, edits: Vec::new(), placing: Some(placing) };
                let done = self.sound_replace_with(tag, target.permutation, new, package.as_deref())?;
                let wav = done.files.get(target.permutation).cloned().ok_or("the take was not written")?;
                (done.package, wav)
            }
            None => self.mix_put(&target, placing, &made.wave.to_wav(), package.as_deref())?,
        };
        let data = self.data_root();
        let dir = super::super::sound_replace::package_dir_in(&data, &package)?;
        let path = mix_beside(&dir.join(&wav));
        self.mix_write(id, &package, &dir, &path)?;
        self.mix_written(id, &package, &path)?;
        Ok(Saved { package, tag: target.tag, path, duration_ms, clipped: made.clipped })
    }

    /// Writes the document and the sounds it plays, as `data` of the
    /// package, so they go where it goes.
    fn mix_write(&mut self, id: u64, package: &str, dir: &Path, path: &Path) -> Result<(), String> {
        let mix = self.mixes.get(id)?;
        let mut document = mix.project().clone();
        document.drop_unused_sources();
        let inside = |p: &Path| -> Result<String, String> {
            let rel = p.strip_prefix(dir).map_err(|e| e.to_string())?;
            Ok(rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
        };
        let parts = parts_of(path);
        let mut files = vec![inside(path)?];
        for (key, source) in &document.sources {
            let part = parts.join(&source.file);
            let name = inside(&part)?;
            // A part's name says what is in it, so one that is there is it.
            if !part.is_file() {
                let wave = mix.waves.get(key).ok_or_else(|| format!("{key} is not read yet"))?;
                write_file(dir, &name, &wave.to_wav())?;
            }
            files.push(name);
        }
        write_file(dir, &files[0], document.to_yaml().as_bytes())?;
        let items: Vec<_> = files.into_iter().map(|f| (Kind::Data, f, None)).collect();
        package_doc::ensure_items(&self.data_root(), package, &items).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// A sound of the package's own: the package and its file there.
    fn mix_put(&mut self, target: &Target, placing: Placing, wav: &[u8], package: Option<&str>) -> Result<(String, String), String> {
        if let Some(maps) = self.mix_elsewhere(&target.tag) {
            return Err(format!("{} is a sound of {maps}: open that level to save over it", target.tag));
        }
        if target.permutation != 0 {
            return Err("a new sound has one take: choose the first".into());
        }
        // A line somebody says comes with the mouth heard in it.
        let spoken = match &placing.class {
            Some(class) => ::workspace::import::speaks(::workspace::import::class_of(class)?),
            None => false,
        };
        let mouth = match spoken {
            true => ::workspace::import::heard(&::workspace::import::read_wav(wav)?)?,
            false => ::sound_edit::Mouth::default(),
        };
        let package = self.save_package(package)?;
        self.mouths_leave(&package, &target.tag)?;
        let data = self.data_root();
        let path = package_doc::put_sound(&data, &package, "", Some((target.tag.as_str(), Default::default())), wav).map_err(|e| e.to_string())?;
        let dir = super::super::sound_replace::package_dir_in(&data, &package)?;
        let rel = path.strip_prefix(&dir).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
        let doc = SoundDoc { class: placing.class, distance: placing.distance, pitch_cents: placing.pitch_cents, mouth, ..SoundDoc::default() };
        doc.check()?;
        let sidecar = ::workspace::import::sidecar_path(&rel);
        write_file(&dir, &sidecar, doc.to_yaml().as_bytes())?;
        package_doc::ensure_items(&data, &package, &[(Kind::Data, sidecar, None)]).map_err(|e| e.to_string())?;
        Ok((package, rel))
    }

    /// The levels of the disc that have a sound called `path`, when the open
    /// one does not.
    fn mix_elsewhere(&mut self, path: &str) -> Option<String> {
        let key = TagKey::new(super::super::music::SND, path);
        let Ok(index) = self.index() else {
            // Not known yet. The game's own are all in `sound`.
            return path.to_ascii_lowercase().starts_with("sound\\").then(|| "the game".to_owned());
        };
        let maps = index.reach(&super::super::graph::Address::tag(&key))?;
        (!maps.is_empty()).then(|| maps.iter().take(3).cloned().collect::<Vec<_>>().join(", "))
    }
}
