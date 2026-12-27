//! Saving a sound of the Sound screen into a package: the finished take, as
//! the build reads it, and the document and its files beside it.
//!
//! ```text
//! <name>-<take>.wav        the finished take
//! <name>-<take>.mix.yaml   the document
//! <name>-<take>.mix/       the sounds it plays, as they came
//! ```
//!
//! One that goes into a looping sound is saved a part at a time, each as below
//! (`loop_save`), and its document is in `sources/music/<its path>/`:
//! `track<n>-<take>.mix.yaml`, `track<n>-alternate-<take>.mix.yaml`,
//! `track<n>-way-out-<take>.mix.yaml` or `detail<n>-<take>.mix.yaml`.
//!
//! A sound the open level has is written over (`app::sound_replace`), in
//! `sources/sounds/<name>/`. Any other is a sound of the package's own
//! (`package_doc::put_sound`), in `sounds/`, with its other takes beside it
//! (`<name>-<take>.wav`), each listed in the settings of the first.
//!
//! The browser saves with this file too, into the package in the page's own
//! files. A take of the level's comes from the disc there, so what needs one
//! says [`READING`](super::super::art_reads::READING) before it writes, and is
//! asked again a frame later.
use std::path::{Path, PathBuf};

use content::package::Kind;
use hostfs::PathExt;
use map::FourCC;
use sound_edit::mixdown::mixdown_of;
use sound_edit::{Permutation, SoundDoc, Target};
use tags::repo::TagKey;

use super::super::audition::sound_named;
use super::super::into_package::Puts;
use super::super::art_reads::is_reading;
use super::super::lsnd::SND;
use super::super::sound_replace::{NewTake, Placing, take_file};
use super::super::package_doc::Moved;
use super::super::{App, package_doc};
use super::Takes;
use super::files::{MIX, mix_beside, parts_of};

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

/// A sound of a package's own: its first take is the item, and its settings
/// list the others.
struct NewSound {
    dir: PathBuf,
    source: String,
    doc: SoundDoc,
}

impl NewSound {
    fn takes(&self) -> usize {
        1 + self.doc.permutations.len()
    }

    /// The file of take `at`, when there is one.
    fn has(&self, at: usize) -> Option<&str> {
        match at.checked_sub(1) {
            None => Some(&self.source),
            Some(i) => self.doc.permutations.get(i).map(|p| p.file.as_str()),
        }
    }

    /// The file take `at` goes in, past the first: its own when it has one,
    /// and never another sound's.
    fn file(&self, at: usize) -> String {
        let stem = self.source.strip_suffix(".wav").unwrap_or(&self.source);
        let own = at.checked_sub(1).and_then(|i| self.doc.permutations.get(i)).map(|p| p.file.as_str());
        let named = |n: usize| if n < 2 { format!("{stem}-{at}.wav") } else { format!("{stem}-{at}-{n}.wav") };
        let free = |f: &String| own == Some(f.as_str()) || hostfs::symlink_metadata(self.dir.join(f)).is_err();
        (1..).map(named).find(free).unwrap_or_else(|| named(1))
    }
}

impl App {
    /// The document take `permutation` of pitch range `range` of sound `tag`
    /// was last made with, in the package Studio saves to.
    pub(super) fn mix_saved(&self, tag: &str, range: usize, permutation: usize) -> Option<PathBuf> {
        self.saved_in(&self.patch_package(None), tag, range, permutation)
    }

    /// [`Self::mix_saved`] in `package`.
    fn saved_in(&self, package: &str, tag: &str, range: usize, permutation: usize) -> Option<PathBuf> {
        let patches = self.patches_read(package).ok()?;
        let first = patches.iter().filter(|p| p.tag == tag).find_map(|p| p.raw.as_ref())?;
        let stem = first.source.strip_suffix("-0.wav")?;
        let dir = self.data_root().join(::workspace::PACKAGES_DIR).join(package);
        let path = mix_beside(&dir.join(take_file(stem, range, permutation)));
        path.fs_is_file().then_some(path)
    }

    /// Where the document of the parts `target` says is kept, in a package.
    pub(super) fn loop_file(target: &Target) -> String {
        format!("{}{MIX}", Self::loop_stem(target))
    }

    /// [`Self::loop_file`] less its ending.
    pub(super) fn loop_stem(target: &Target) -> String {
        let into = target.looping.unwrap_or_default();
        let which = match into.detail {
            Some(n) => format!("detail{n}"),
            None if into.way_out => format!("track{}-way-out", into.track),
            None if into.alternate => format!("track{}-alternate", into.track),
            None => format!("track{}", into.track),
        };
        format!("sources/music/{}/{which}-{}", target.tag.replace('\\', "/"), target.permutation)
    }

    /// The document the parts `target` says were last made with, in the
    /// package Studio saves to.
    pub(super) fn loop_saved(&self, target: &Target) -> Option<PathBuf> {
        self.loop_saved_in(&self.patch_package(None), target)
    }

    /// [`Self::loop_saved`] in `package`.
    pub(super) fn loop_saved_in(&self, package: &str, target: &Target) -> Option<PathBuf> {
        let dir = self.data_root().join(::workspace::PACKAGES_DIR).join(package);
        let path = dir.join(Self::loop_file(target));
        path.fs_is_file().then_some(path)
    }

    /// Sound `id` is what the document at `path` of `package` has.
    pub(super) fn mix_written(&mut self, id: u64, package: &str, path: &Path) -> Result<(), String> {
        self.packages_changed();
        #[cfg(feature = "native")]
        self.play_sound_saved(package);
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
        // Whether it goes over a sound of the level's is asked of its tags.
        self.sync_tags();
        let mix = self.mixes.get_mut(id)?;
        let target = match &mix.project().target {
            Some(target) => target.clone(),
            None => {
                let new = Target::new(&mix.new_path());
                mix.step("Goes into", None, |p| {
                    (p.target, p.taken) = (Some(new.clone()), None);
                    Ok(())
                })?;
                new
            }
        };
        let package = package.map(str::to_owned).or_else(|| mix.package.clone());
        if target.looping.is_some() {
            return self.mix_save_loop(id, &target, package.as_deref());
        }
        #[cfg(not(feature = "native"))]
        if let Some(tag) = sound_named(self.shown_tags(), &target.tag) {
            self.sound_whole(tag)?;
        }
        let mix = self.mixes.get_mut(id)?;
        let made = {
            // A copy, so what plays goes on.
            let mixer = mix.mixer().map(|m| m.clone()).ok_or("its sounds are still being read")?;
            mixdown_of(&mixer, None, &mix.output())?
        };
        let duration_ms = made.wave.duration_ms();
        let placing = Placing { class: target.class.clone(), distance: target.distance, pitch_cents: target.pitch_cents };
        let (package, wav) = match sound_named(self.shown_tags(), &target.tag) {
            Some(tag) => {
                let new = NewTake { wave: made.wave, edits: Vec::new(), placing: Some(placing) };
                let done = self.sound_replace_with(tag, target.range, target.permutation, new, package.as_deref())?;
                (done.package, done.file)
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
    pub(super) fn mix_write(&mut self, id: u64, package: &str, dir: &Path, path: &Path) -> Result<(), String> {
        let mix = self.mixes.get(id)?;
        let mut document = mix.project().clone();
        document.drop_unused_sources();
        let inside = |p: &Path| -> Result<String, String> {
            let rel = p.strip_prefix(dir).map_err(|e| e.to_string())?;
            Ok(rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
        };
        let parts = parts_of(path);
        let mut puts = Puts::new(dir);
        let mut files = vec![inside(path)?];
        for (key, source) in &document.sources {
            let part = parts.join(&source.file);
            let name = inside(&part)?;
            // A part's name says what is in it, so one that is there is it.
            if !part.fs_is_file() {
                let wave = mix.waves.get(key).ok_or_else(|| format!("{key} is not read yet"))?;
                puts.file(&name, &wave.to_wav())?;
            }
            files.push(name);
        }
        puts.file(&files[0], document.to_yaml().as_bytes())?;
        let items: Vec<_> = files.into_iter().map(|f| (Kind::Data, f, None)).collect();
        puts.items(&self.data_root(), package, &items)?;
        puts.record(package)?;
        // Files that were there already are not what the lock has.
        package_doc::relock(dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The sound of `package`'s own that is called `path`, if it has one.
    fn new_sound(&self, package: &str, path: &str) -> Result<Option<NewSound>, String> {
        let (dir, sounds) = package_doc::sound_sources(&self.data_root(), package).map_err(|e| e.to_string())?;
        let found = sounds.into_iter().find(|(tag, source)| tag.eq_ignore_ascii_case(path) && !source.ends_with(::sound_edit::mouths::EXTENSION));
        let Some((_, source)) = found else { return Ok(None) };
        let settings = dir.join(::workspace::import::sidecar_path(&source));
        let said = |e: String| format!("{}: {e}", settings.display());
        let doc = match hostfs::read_to_string(&settings) {
            Ok(text) => SoundDoc::from_yaml(&text).map_err(said)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => SoundDoc::default(),
            Err(e) => return Err(said(e.to_string())),
        };
        Ok(Some(NewSound { dir, source, doc }))
    }

    /// What of `package`'s own sound `path` changes when its take `at`, which
    /// is not its first, is taken out. The others keep their files.
    pub(super) fn new_take_out(&self, package: &str, path: &str, at: usize) -> Result<Vec<Moved>, String> {
        let no = || format!("{package} has added no take {} to {path}", at + 1);
        let NewSound { source, mut doc, .. } = self.new_sound(package, path)?.ok_or_else(no)?;
        let place = at.checked_sub(1).filter(|i| *i < doc.permutations.len()).ok_or_else(no)?;
        let gone = doc.permutations.remove(place);
        doc.check()?;
        Ok(vec![Moved::out(gone.file), Moved::written(::workspace::import::sidecar_path(&source), doc.to_yaml())])
    }

    /// How many takes the sound of `package`'s own that is called `path` has:
    /// none when there is none.
    pub(super) fn new_sound_takes(&self, package: &str, path: &str) -> usize {
        self.new_sound(package, path).ok().flatten().map_or(0, |s| s.takes())
    }

    /// The takes of the sound that sound `id` goes into: the level's with
    /// those the package adds that a save of it goes to, or those of a sound
    /// of the package's own, which has none before its first save. A looping
    /// sound's are its loop's.
    pub fn mix_takes(&mut self, id: u64) -> Takes {
        let Ok(mix) = self.mixes.get(id) else { return Takes::default() };
        let Some(target) = mix.project().target.clone() else { return Takes::default() };
        let package = self.patch_package(mix.package.as_deref());
        let map = self.shown_map_name().unwrap_or_default();
        // Asked every frame: read once until a package changes.
        let key = format!("{}|{}|{package}|{map}|{}|{:?}|{}|{}", self.package_sets.rev(), self.shown_tags().rev(), target.tag, target.looping, target.range, target.permutation);
        if let Some((k, takes)) = &mix.takes
            && *k == key
        {
            return takes.clone();
        }
        let takes = match sound_named(self.shown_tags(), &target.tag) {
            _ if target.looping.is_some() => {
                // Of one that can't be saved into, what the level has.
                match self.mix_loop_takes(&package, &target) {
                    Ok(takes) => takes,
                    // Known in a frame or two.
                    Err(why) if is_reading(&why) => return Takes::default(),
                    Err(_) => self.level_loop_takes(&target),
                }
            }
            Some(tag) => {
                let info = self.sound_info(tag);
                if info.as_ref().is_err_and(|why| is_reading(&why.to_string())) {
                    return Takes::default();
                }
                let own = info.ok().and_then(|info| info.ranges.get(target.range).map(Vec::len));
                let has = self.sound_takes_with(tag, &package).ok();
                let whole = super::super::edit_lines::tag_ref(self.shown_tags(), tag);
                Takes {
                    count: has.and_then(|has| has.get(target.range).copied()).unwrap_or(0),
                    own: own.unwrap_or(0),
                    adds: true,
                    saved: whole.and_then(|tag| self.saved_in(&package, &tag, target.range, target.permutation)),
                    ..Takes::default()
                }
            }
            None => match self.new_sound(&package, &target.tag).ok().flatten() {
                Some(sound) => Takes {
                    count: sound.takes(),
                    own: 1,
                    adds: true,
                    saved: sound.has(target.permutation).map(|file| mix_beside(&sound.dir.join(file))).filter(|p| p.fs_is_file()),
                    ..Takes::default()
                },
                None => Takes::default(),
            },
        };
        if let Ok(mix) = self.mixes.get_mut(id) {
            mix.takes = Some((key, takes.clone()));
        }
        takes
    }

    /// A sound of the package's own: the package and its file there.
    pub(super) fn mix_put(&mut self, target: &Target, placing: Placing, wav: &[u8], package: Option<&str>) -> Result<(String, String), String> {
        if let Some(maps) = self.mix_elsewhere(SND, &target.tag) {
            return Err(format!("{} is a sound of {maps}: open that level to save over it", target.tag));
        }
        let at = target.permutation;
        if target.range != 0 {
            return Err("a new sound has one pitch range: choose the first".into());
        }
        let package = self.save_package(package)?;
        let had = self.new_sound(&package, &target.tag)?;
        match had.as_ref().map_or(0, NewSound::takes) {
            0 if at > 0 => return Err("the sound is new: its first take is saved first".into()),
            takes if at > takes => return Err(format!("the sound has {takes} takes: this is one of them, or take {}", takes + 1)),
            _ => {}
        }
        let mut doc = had.as_ref().map(|s| s.doc.clone()).unwrap_or_default();
        // The first take has the say of what the sound is. Another adds to it.
        let said = Placing { class: doc.class.take(), distance: doc.distance, pitch_cents: doc.pitch_cents };
        let placing = if at == 0 { placing } else { placing.over(said) };
        // A line somebody says comes with the mouth heard in it.
        let spoken = match &placing.class {
            Some(class) => ::workspace::import::speaks(::workspace::import::class_of(class)?),
            None => false,
        };
        let clip = ::workspace::import::read_wav(wav)?;
        let mouth = match spoken {
            true => ::workspace::import::heard(&clip)?,
            false => ::sound_edit::Mouth::default(),
        };
        (doc.replace, doc.class, doc.distance, doc.pitch_cents) = (false, placing.class, placing.distance, placing.pitch_cents);
        let data = self.data_root();
        let mut items = Vec::new();
        let (mut puts, first, rel) = match had.filter(|_| at > 0) {
            Some(had) => {
                ::workspace::import::encode(&clip)?;
                let file = had.file(at);
                let new = Permutation { mouth, ..Permutation::new(&file) };
                match doc.permutations.get_mut(at - 1) {
                    Some(p) => *p = Permutation { weight: p.weight, gain_db: p.gain_db, skip_fraction: p.skip_fraction, ..new },
                    None => doc.permutations.push(new),
                }
                doc.check()?;
                self.mouths_leave(&package, &target.tag)?;
                let mut puts = Puts::new(&had.dir);
                puts.file(&file, wav)?;
                items.push((Kind::Sound, file.clone(), None));
                (puts, had.source, file)
            }
            None => {
                doc.edits.clear();
                doc.mouth = mouth;
                doc.check()?;
                self.mouths_leave(&package, &target.tag)?;
                let path = package_doc::put_sound(&data, &package, "", Some((target.tag.as_str(), Default::default())), wav).map_err(|e| e.to_string())?;
                let dir = super::super::sound_replace::package_dir_in(&data, &package)?;
                let rel = path.strip_prefix(&dir).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
                (Puts::new(&dir), rel.clone(), rel)
            }
        };
        let sidecar = ::workspace::import::sidecar_path(&first);
        puts.file(&sidecar, doc.to_yaml().as_bytes())?;
        items.push((Kind::Data, sidecar, None));
        puts.items(&data, &package, &items)?;
        puts.record(&package)?;
        Ok((package, rel))
    }

    /// The levels of the disc that have a tag of `group` called `path`, when
    /// the open one does not.
    pub(super) fn mix_elsewhere(&mut self, group: FourCC, path: &str) -> Option<String> {
        let key = TagKey::new(group, path);
        let Ok(index) = self.index() else {
            // Not known yet. The game's own are all in `sound`.
            return path.to_ascii_lowercase().starts_with("sound\\").then(|| "the game".to_owned());
        };
        let maps = index.reach(&super::super::graph::Address::tag(&key))?;
        (!maps.is_empty()).then(|| maps.iter().take(3).cloned().collect::<Vec<_>>().join(", "))
    }
}
