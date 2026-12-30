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
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use content::package::{Item, Kind};
use hostfs::PathExt;
use map::FourCC;
use sound_edit::mixdown::{label_mixdowns_of, mixdown_of};
use sound_edit::{Permutation, SoundDoc, Target};
use tags::repo::TagKey;

use super::super::audition::sound_named;
use super::super::art_reads::is_reading;
use super::super::lsnd::{LSND, SND};
use super::super::sound_replace::{NewTake, Placing, take_file};
use super::super::package_doc::Moved;
use super::super::{App, package_doc};
use super::Takes;
use super::files::{MIX, mix_beside, parts_of};

/// Why a save has to wait. The save is taken on for then (`saving`).
#[cfg(feature = "native")]
pub(super) const TAGS_READING: &str = "The game's tags are still being read";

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
        format!("sources/music/{}/{which}-{}", content::package::short_path(&target.tag).replace('\\', "/"), target.permutation)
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
        let mix = self.mixes.get(id)?;
        let package = package.map(str::to_owned).or_else(|| mix.package.clone());
        let given = mix.project().target.clone();
        let goes = given.clone().unwrap_or_else(|| Target::new(&mix.new_path()));
        let target = self.mix_goes_into(goes, package.as_deref())?;
        if given.as_ref() != Some(&target) {
            let (into, new) = (target.clone(), given.is_none());
            let mix = self.mixes.get_mut(id)?;
            if new {
                mix.step("Goes into", None, |p| {
                    p.target = Some(into);
                    p.taken = None;
                    Ok(())
                })?;
            } else {
                // The person chose it: that it is in the package's own folder
                // is no step of theirs, so one Undo takes the choice back.
                mix.place_target(into);
            }
        }
        if target.looping.is_some() {
            return self.mix_save_loop(id, &target, package.as_deref());
        }
        #[cfg(not(feature = "native"))]
        if let Some(tag) = sound_named(self.shown_tags(), &target.tag) {
            self.sound_whole(tag)?;
        }
        if !target.labels.is_empty() {
            return self.mix_save_labels(id, &target, package.as_deref());
        }
        let mix = self.mixes.get_mut(id)?;
        let made = {
            // A copy, so what plays goes on.
            let mixer = mix.mixer().map(|m| m.clone()).ok_or("its sounds are still being read")?;
            mixdown_of(&mixer, None, &mix.output())?
        };
        let duration_ms = made.wave.duration_ms();
        let placing = Placing::from(&target);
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

    /// `target` as a save to `package` writes it: a new sound goes in the
    /// package's own folder, and the game's stays where it is.
    fn mix_goes_into(&mut self, target: Target, package: Option<&str>) -> Result<Target, String> {
        if self.mix_is_the_games(&target) {
            return Ok(target);
        }
        let (group, what) = if target.looping.is_some() { (LSND, "a looping sound") } else { (SND, "a sound") };
        self.mix_is_new(group, &target.tag, what)?;
        let tag = self.own_path(package, &target.tag)?;
        Ok(Target { tag, ..target })
    }

    /// Whether the open level has the sound, or the looping sound, that
    /// `target` is in.
    fn mix_is_the_games(&self, target: &Target) -> bool {
        match target.looping {
            Some(_) => self.loop_tag(&target.tag).is_some(),
            None => sound_named(self.shown_tags(), &target.tag).is_some(),
        }
    }

    /// Save a batch from one mix render. If a later write fails, put
    /// back the package changes already recorded by the save.
    fn mix_save_labels(&mut self, id: u64, target: &Target, package: Option<&str>) -> Result<Saved, String> {
        let mix = self.mixes.get(id)?;
        let mixer = mix.mixer().map(|m| m.clone()).ok_or("Its sounds are still being read")?;
        let made = label_mixdowns_of(&mixer, &target.labels, &mix.output())?;
        let duration_ms = made.iter().map(|(_, made)| made.wave.duration_ms()).sum();
        let clipped = made.iter().map(|(_, made)| made.clipped).sum();
        let package = self.save_package(package)?;
        let before = self.change_list(&package)?.len();
        let native_tag = sound_named(self.shown_tags(), &target.tag);
        let audition = native_tag.map(|_| self.audition.replaced.clone());
        let placing = Placing::from(target);
        let written = (|| {
            let wav = match native_tag {
                Some(tag) => {
                    let takes = made.into_iter().map(|(_, made)| (made.wave, Vec::new())).collect();
                    self.sound_replace_takes(tag, target.range, target.permutation, takes, Some(placing), Some(&package))?.file
                }
                None => {
                    let wavs: Vec<_> = made.into_iter().map(|(_, made)| made.wave.to_wav()).collect();
                    let waves: Vec<_> = wavs.iter().map(Vec::as_slice).collect();
                    self.mix_put_many(target, placing, &waves, Some(&package))?.1
                }
            };
            let dir = super::super::sound_replace::package_dir_in(&self.data_root(), &package)?;
            let path = mix_beside(&dir.join(wav));
            self.mix_write(id, &package, &dir, &path)?;
            self.mix_written(id, &package, &path)?;
            Ok::<_, String>(path)
        })();
        let path = match written {
            Ok(path) => path,
            Err(why) => {
                let mut changes = self.change_list(&package)?.into_iter().skip(before).map(|c| c.id).collect();
                self.changes_revert(&package, &mut changes, "Restore after a failed label save")
                    .map_err(|error| format!("{why}. Could not restore {package}: {error}"))?;
                if let Some(audition) = audition {
                    self.audition.replaced = audition;
                }
                return Err(why);
            }
        };
        Ok(Saved { package, tag: target.tag.clone(), path, duration_ms, clipped })
    }

    /// Writes the document and the sounds it plays, as `data` of the
    /// package, so they go where it goes.
    pub(super) fn mix_write(&mut self, id: u64, package: &str, dir: &Path, path: &Path) -> Result<(), String> {
        let mix = self.mixes.get(id)?;
        let mut document = mix.project().clone();
        document.drop_unused_sources();
        let inside = |p: &Path| -> Result<String, String> {
            let rel = p.strip_prefix(dir).map_err(|e| e.to_string())?;
            Ok(hostfs::slash_path(rel))
        };
        let parts = parts_of(path);
        let mut writes = BTreeMap::new();
        let file = inside(path)?;
        let mut items = vec![(Kind::Data, file.clone())];
        for (key, source) in &document.sources {
            let part = parts.join(&source.file);
            let name = inside(&part)?;
            // A part's name says what is in it, so one that is there is it.
            if !part.fs_is_file() {
                let wave = mix.waves.get(key).ok_or_else(|| format!("{key} is not read yet"))?;
                writes.insert(name.clone(), Some(wave.to_wav()));
            }
            items.push((Kind::Data, name));
        }
        writes.insert(file, Some(document.to_yaml().into_bytes()));
        self.mix_assets(package, "Save sound tracks", items, &writes)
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
        let mut target = target;
        if !self.mix_is_the_games(&target)
            && let Ok(tag) = self.own_path_shown(Some(&package), &target.tag)
        {
            target.tag = tag;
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
        self.mix_put_many(target, placing, &[wav], package)
    }

    fn mix_put_many(
        &mut self, target: &Target, placing: Placing, waves: &[&[u8]], package: Option<&str>,
    ) -> Result<(String, String), String> {
        let first = *waves.first().ok_or("Choose at least one take")?;
        self.mix_is_new(SND, &target.tag, "a sound")?;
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
        let said = Placing { class: doc.class.take(), distance: doc.distance, pitch_cents: doc.pitch_cents, volume_db: doc.volume_db, format: doc.format };
        let placing = if at == 0 { placing } else { placing.over(said) };
        // A line somebody says comes with the mouth heard in it.
        let spoken = match &placing.class {
            Some(class) => ::workspace::import::speaks(::workspace::import::class_of(class)?),
            None => false,
        };
        let mut mouths = waves.iter().map(|wav| {
            let clip = ::workspace::import::read_wav(wav)?;
            ::workspace::import::encode(&clip)?;
            if spoken { ::workspace::import::heard(&clip) } else { Ok(sound_edit::Mouth::default()) }
        }).collect::<Result<Vec<_>, String>>()?.into_iter();
        (doc.replace, doc.class, doc.distance, doc.pitch_cents) = (false, placing.class, placing.distance, placing.pitch_cents);
        doc.volume_db = placing.volume_db;
        doc.format = placing.format;
        doc.check()?;
        let data = self.data_root();
        let dir = super::super::sound_replace::package_dir_in(&data, &package)?;
        self.mouths_leave(&package, &target.tag)?;
        let first_path = if at == 0 {
            doc.edits.clear();
            doc.mouth = mouths.next().ok_or("The first take has no settings")?;
            let path = package_doc::put_sound(&data, &package, "", Some((target.tag.as_str(), Default::default())), first).map_err(|e| e.to_string())?;
            hostfs::slash_path(path.strip_prefix(&dir).map_err(|e| e.to_string())?)
        } else {
            had.as_ref().map(|sound| sound.source.clone()).ok_or("The sound has no first take")?
        };
        let sound = NewSound { dir, source: first_path, doc };
        let mut rel = sound.source.clone();
        let mut writes = BTreeMap::new();
        let mut items = Vec::new();
        let mut doc = sound.doc.clone();
        for (i, (wav, mouth)) in (at.max(1)..).zip(waves.iter().skip(usize::from(at == 0)).zip(mouths)) {
            let file = sound.file(i);
            let new = Permutation { mouth, ..Permutation::new(&file) };
            match doc.permutations.get_mut(i - 1) {
                Some(p) => *p = Permutation { weight: p.weight, gain_db: p.gain_db, skip_fraction: p.skip_fraction, ..new },
                None => doc.permutations.push(new),
            }
            writes.insert(file.clone(), Some(wav.to_vec()));
            items.push((Kind::Sound, file.clone()));
            if i == at {
                rel = file;
            }
        }
        doc.check()?;
        let sidecar = ::workspace::import::sidecar_path(&sound.source);
        writes.insert(sidecar.clone(), Some(doc.to_yaml().into_bytes()));
        items.push((Kind::Data, sidecar));
        self.mix_assets(&package, "Save sound takes", items, &writes)?;
        Ok((package, rel))
    }

    fn mix_assets(
        &self,
        package: &str,
        name: &str,
        items: Vec<(Kind, String)>,
        writes: &BTreeMap<String, Option<Vec<u8>>>,
    ) -> Result<(), String> {
        let data = self.data_root();
        let before = package_doc::manifest_of(&data, package).map_err(|why| why.to_string())?;
        let mut after = before.clone();
        for (kind, source) in items {
            if !after.items.iter().any(|item| item.kind == kind && item.source.as_ref() == Some(&source)) {
                after.items.push(Item {
                    kind, source: Some(source), inputs: Vec::new(), tag: None, maps: Default::default(),
                    replaces: None, was: None, like: None, preset: None,
                });
            }
        }
        package_doc::put_asset_set(&data, package, &before, &after, writes, name.to_owned())
            .map(drop).map_err(|why| why.to_string())
    }

    /// Refuses a `path` that is `what` of another level of the disc, which
    /// the open one does not have.
    pub(super) fn mix_is_new(&mut self, group: FourCC, path: &str, what: &str) -> Result<(), String> {
        let key = TagKey::new(group, path);
        let Ok(index) = self.index() else {
            // The game's own are all in `sound`: whether this is one is not
            // known until the tags have been read.
            let Some((_, rest)) = path.split_once('\\').filter(|(top, _)| top.eq_ignore_ascii_case("sound")) else {
                return Ok(());
            };
            #[cfg(feature = "native")]
            if self.index_status()["state"] == "building" {
                return Err(TAGS_READING.into());
            }
            return Err(format!(
                "The game's own sounds are in sound\\, and its tags are not read, so {path} may be one. Read them on Home, or call it sounds\\{rest}"
            ));
        };
        let maps = index.reach(&super::super::graph::Address::tag(&key)).unwrap_or_default();
        if maps.is_empty() {
            return Ok(());
        }
        let maps = maps.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        Err(format!("{path} is {what} of {maps}: open that level to save over it"))
    }
}
