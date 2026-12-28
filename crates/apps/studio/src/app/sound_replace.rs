//! Replace a permutation of a `snd!` from a WAV or FLAC file
//! (docs/apps/studio/rich-editors.md, "Replace a permutation").
//!
//! The map's sound is written over in place by the package build, never in
//! the open map: Studio writes the package's files and one `raw` patch of
//! the tag, and the `sound` builder (`workspace::sound`, `replace: true`)
//! encodes every permutation as Xbox ADPCM, which the engine's own path
//! decodes (`sound-clips`). The package gets:
//!
//! ```text
//! sources/sounds/<leaf>/<leaf>-0.wav         permutation 0 (the raw patch's source)
//! sources/sounds/<leaf>/<leaf>-0.sound.yaml  replace: true, edits, mouth, permutations
//! sources/sounds/<leaf>/<leaf>-<i>.wav       permutation i (data items)
//! sources/sounds/<leaf>/<leaf>-pitch<n>-<i>.wav  permutation i of the nth pitch range, from the second
//! ```
//!
//! The replaced permutation is the imported file, kept whole, with a trim
//! to `start_ms`..`end_ms` in the sidecar; the others are the map's audio,
//! decoded (so a codec stream needs the source's executable, like playing
//! it), with their gain and skip fraction. A permutation with a mouth curve
//! keeps it, whether the map or the package gave it one; a replaced one gets
//! a new curve at its new length from `sound_edit::lipsync::auto`, and so
//! does one that had none when the sound's class moves a mouth. Every pitch
//! range of the sound is written, each with the pitches it plays. A range can
//! be given takes more than the map's sound has, one after its last.
//!
//! The replacement plays here at once ([`App::sound_replacement`]); a
//! paired game hears it after the package builds (`game.preview` with
//! `what: "sound"` on the built map).
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use ::workspace::patches::{Patch, RawOp};
use map::TagId;
use sound_edit::lipsync::{self, AutoOptions};
use sound_edit::{Edit, Permutation, SoundDoc, Wave};

use super::App;
pub(super) use super::into_package::package_dir_in;
use super::into_package::Puts;
use super::audition::wave_of;
use super::package_doc::Moved;
use super::patch_store::patches_replace;

/// What [`App::sound_replace`] wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Replaced {
    pub package: String,
    /// The `raw` patch's id.
    pub patch: String,
    /// The files written into the package.
    pub files: Vec<String>,
    /// The new permutation's own.
    pub file: String,
    /// Of every pitch range.
    pub permutations: usize,
    /// The new permutation's length, ms, after the trim.
    pub duration_ms: u64,
    /// Ticks of the new mouth curve; none for a sound that moves none.
    pub mouth_ticks: Option<usize>,
}

impl Replaced {
    /// It in a sentence.
    pub fn said(&self) -> String {
        format!("replaced in {} ({}): {} permutations as Xbox ADPCM when the package builds", self.package, self.patch, self.permutations)
    }
}

/// The label a sound's replacement patch carries, so a later one replaces
/// it.
pub fn replace_label(tag: &str) -> String {
    format!("replace {tag}")
}

/// The mouth ticks `ms` of audio takes (30 Hz, rounded up).
pub fn mouth_ticks(ms: u64) -> usize {
    (ms * u64::from(lipsync::HZ)).div_ceil(1000) as usize
}

/// A trim of `start_ms` to `end_ms` of a wave `whole_ms` long, or none when
/// it keeps everything.
pub fn trim(start_ms: f64, end_ms: Option<f64>, whole_ms: f64) -> Result<Option<Edit>, String> {
    if !(start_ms.is_finite() && start_ms >= 0.0 && start_ms < whole_ms) {
        return Err(format!("start_ms: 0 to under the file's {whole_ms} ms"));
    }
    if end_ms.is_some_and(|e| !(e.is_finite() && e > start_ms)) {
        return Err("end_ms: after start_ms".into());
    }
    let end_ms = end_ms.filter(|&e| e < whole_ms);
    Ok((start_ms > 0.0 || end_ms.is_some()).then_some(Edit::Trim { start_ms, end_ms }))
}

/// What a sound says of how it is heard; a setting left out keeps what the
/// map's sound has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placing {
    /// A sound class, by name or number.
    pub class: Option<String>,
    pub distance: Option<[f64; 2]>,
    pub pitch_cents: Option<[i16; 2]>,
    pub volume_db: Option<[f64; 2]>,
    pub format: Option<sound_edit::GameFormat>,
}

impl From<&sound_edit::Target> for Placing {
    fn from(target: &sound_edit::Target) -> Self {
        Self {
            class: target.class.clone(), distance: target.distance, pitch_cents: target.pitch_cents,
            volume_db: target.volume_db, format: target.format,
        }
    }
}

impl Placing {
    /// It, with what it leaves out as `said` has it.
    pub(super) fn over(self, said: Placing) -> Placing {
        Placing {
            class: self.class.or(said.class),
            distance: self.distance.or(said.distance),
            pitch_cents: self.pitch_cents.or(said.pitch_cents),
            volume_db: self.volume_db.or(said.volume_db),
            format: self.format.or(said.format),
        }
    }
}

/// A take to put in a permutation's place.
pub struct NewTake {
    pub wave: Wave,
    /// Edits of `wave` the build applies.
    pub edits: Vec<Edit>,
    /// `None` keeps what an earlier replacement said.
    pub placing: Option<Placing>,
}

/// The files a replacement of the sound `tag` goes in: its leaf's folder,
/// or one with a number when `patches` have another sound of that leaf
/// there.
fn stem_of(tag: &str, leaf: &str, patches: &[Patch]) -> String {
    let named = |n: usize| if n < 2 { leaf.to_owned() } else { format!("{leaf}-{n}") };
    let taken = |name: &str| {
        let folder = format!("sources/sounds/{name}/");
        patches.iter().any(|p| p.tag != tag && p.raw.as_ref().is_some_and(|r| r.source.starts_with(&folder)))
    };
    let name = (1..).map(named).find(|n| !taken(n)).unwrap_or_else(|| leaf.to_owned());
    format!("sources/sounds/{name}/{name}")
}

/// The file permutation `permutation` of pitch range `range` goes in, at
/// `stem`.
pub(super) fn take_file(stem: &str, range: usize, permutation: usize) -> String {
    match range {
        0 => format!("{stem}-{permutation}.wav"),
        n => format!("{stem}-pitch{}-{permutation}.wav", n + 1),
    }
}

/// A take by its pitch range and its place in it.
type Place = (usize, usize);

/// The places of the takes a replacement's settings list, in their order.
fn places(doc: &SoundDoc) -> Vec<Place> {
    let mut next = BTreeMap::new();
    let ranges = std::iter::once(0).chain(doc.permutations.iter().map(|p| p.range));
    ranges
        .map(|range| {
            let next = next.entry(range).or_insert(0);
            *next += 1;
            (range, *next - 1)
        })
        .collect()
}

/// The settings an earlier replacement wrote at `stem`; none when there is
/// no whole one: it has a take for each of the map's, `counts` of them in
/// each pitch range, and may have more.
fn settings_at(dir: &Path, stem: &str, counts: &[usize]) -> Option<SoundDoc> {
    let first = format!("{stem}-0.wav");
    let text = hostfs::read_to_string(dir.join(::workspace::import::sidecar_path(&first))).ok()?;
    let doc = SoundDoc::from_yaml(&text).ok().filter(|d| d.replace)?;
    let has = places(&doc);
    let whole = has.iter().all(|(r, _)| *r < counts.len()) && counts.iter().enumerate().all(|(r, n)| (0..*n).all(|i| has.contains(&(r, i))));
    whole.then_some(doc)
}

/// The takes an earlier replacement wrote at `stem`, each its file's audio
/// and its settings, and what it said of the sound ([`settings_at`]).
fn written(dir: &Path, stem: &str, counts: &[usize]) -> Option<(BTreeMap<Place, (Wave, Permutation)>, Placing)> {
    let first = format!("{stem}-0.wav");
    let doc = settings_at(dir, stem, counts)?;
    let at = places(&doc);
    let own = Permutation { edits: doc.edits, mouth: doc.mouth, ..Permutation::new(&first) };
    let takes = std::iter::once(own)
        .chain(doc.permutations)
        .map(|p| {
            let bytes = hostfs::read(dir.join(&p.file)).ok()?;
            Some((Wave::from_wav(&bytes).ok()?, p))
        })
        .zip(at)
        .map(|(take, at)| Some((at, take?)))
        .collect::<Option<BTreeMap<_, _>>>()?;
    Some((takes, Placing { class: doc.class, distance: doc.distance, pitch_cents: doc.pitch_cents, volume_db: doc.volume_db, format: doc.format }))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The last replacement of permutation `permutation` of range `range`
    /// of `id` made here, after its trim.
    pub fn sound_replacement(&self, id: TagId, range: usize, permutation: usize) -> Option<Arc<Wave>> {
        let (map, id) = self.sound_key(id);
        self.audition.replaced.get(&(map, id, range, permutation)).cloned()
    }

    /// `files` of package `pkg` were put back as they were. The game has them
    /// once its map is loaded again, and what was made here of a sound is not
    /// what the package has any more.
    pub(super) fn sound_files_back(&mut self, pkg: &str, files: &[String]) -> Result<(), String> {
        self.note_sound_files_back(pkg, files)?;
        if files.iter().any(|file| file.ends_with(".wav") || file.ends_with(".sound.yaml")) {
            self.audition.replaced.clear();
        }
        Ok(())
    }

    /// Marks restored files for a game reload. A mix's own undo also
    /// restores the audition takes it changed.
    pub(super) fn note_sound_files_back(&mut self, pkg: &str, files: &[String]) -> Result<(), String> {
        if !files.is_empty() {
            let list = self.patches_read(pkg)?;
            self.note_files(pkg, &list, files);
        }
        Ok(())
    }

    /// Replace permutation `permutation` of pitch range `range` of sound
    /// `id` with `file` (WAV or FLAC) from `start_ms` to `end_ms` (its end
    /// with none), in package `package` (the write target, else
    /// `scratch`). See the module doc for what is written and refused.
    #[allow(clippy::too_many_arguments)]
    pub fn sound_replace(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        file: &Path,
        start_ms: f64,
        end_ms: Option<f64>,
        package: Option<&str>,
    ) -> Result<Replaced, String> {
        let bytes = hostfs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let wave = Wave::from_audio(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        let edits: Vec<Edit> = trim(start_ms, end_ms, wave.duration_ms() as f64)?.into_iter().collect();
        self.sound_replace_with(id, range, permutation, NewTake { wave, edits, placing: None }, package)
            .map_err(|e| format!("{}: {e}", file.display()))
    }

    /// How many takes sound `id` has in each of its pitch ranges once
    /// `package` is built: the map's, and those the package adds.
    pub fn sound_takes_with(&mut self, id: TagId, package: &str) -> Result<Vec<usize>, String> {
        let info = self.sound_info(id).map_err(|e| e.to_string())?;
        let counts: Vec<usize> = info.ranges.iter().map(Vec::len).collect();
        let tag = super::edit_lines::tag_ref(self.shown_tags(), id).ok_or("the sound has no path in this map")?;
        let patches = self.patches_read(package)?;
        let Some(first) = patches.iter().filter(|p| p.tag == tag).find_map(|p| p.raw.as_ref()) else { return Ok(counts) };
        let Some(stem) = first.source.strip_suffix("-0.wav") else { return Ok(counts) };
        let dir = self.data_root().join(::workspace::PACKAGES_DIR).join(package);
        let Some(doc) = settings_at(&dir, stem, &counts) else { return Ok(counts) };
        let mut has = vec![0; counts.len()];
        for (range, _) in places(&doc) {
            has[range] += 1;
        }
        Ok(has)
    }

    /// What of `package`'s replacement of sound `id` changes when take
    /// `permutation` of pitch range `range`, which it added, is taken out:
    /// its files, and where they are. The takes after it are one less.
    pub(super) fn sound_take_out(&mut self, id: TagId, range: usize, permutation: usize, package: &str) -> Result<(String, Vec<Moved>), String> {
        let info = self.sound_info(id).map_err(|e| e.to_string())?;
        let counts: Vec<usize> = info.ranges.iter().map(Vec::len).collect();
        if counts.get(range).is_none_or(|n| permutation < *n) {
            return Err(format!("take {} is one the level's sound has", permutation + 1));
        }
        let tag = super::edit_lines::tag_ref(self.shown_tags(), id).ok_or("the sound has no path in this map")?;
        let no = || format!("{package} has added no take {} to {tag}", permutation + 1);
        let patches = self.patches_read(package)?;
        let first = patches.iter().filter(|p| p.tag == tag).find_map(|p| p.raw.as_ref()?.source.strip_suffix("-0.wav"));
        let stem = first.ok_or_else(no)?.to_owned();
        let dir = self.data_root().join(::workspace::PACKAGES_DIR).join(package);
        let mut doc = settings_at(&dir, &stem, &counts).ok_or_else(no)?;
        // The first of all is the settings' own, and no added one.
        let at = places(&doc).iter().position(|p| *p == (range, permutation)).and_then(|at| at.checked_sub(1)).ok_or_else(no)?;
        let mut moves = vec![Moved::out(doc.permutations.remove(at).file)];
        for ((r, i), take) in places(&doc).into_iter().skip(1).zip(&mut doc.permutations) {
            if r != range || i < permutation {
                continue;
            }
            let to = take_file(&stem, r, i);
            let from = std::mem::replace(&mut take.file, to.clone());
            if from != to {
                moves.push(Moved { from, to: Some(to), bytes: None });
            }
        }
        doc.check()?;
        moves.push(Moved::written(::workspace::import::sidecar_path(&format!("{stem}-0.wav")), doc.to_yaml()));
        Ok((stem, moves))
    }

    /// Take `permutation` of pitch range `range` of sound `id` of map `map` is
    /// taken out: those after it that were made here are heard as one less.
    /// It and those, as they were ([`Self::replaced_back`]).
    pub(super) fn replaced_out(&mut self, (map, id): &(String, TagId), range: usize, permutation: usize) -> Vec<(usize, Arc<Wave>)> {
        let replaced = &mut self.audition.replaced;
        let all: Vec<_> = replaced.keys().filter(|k| (&k.0, k.1, k.2) == (map, *id, range) && k.3 >= permutation).cloned().collect();
        let were: Vec<_> = all.into_iter().filter_map(|k| Some((k.3, replaced.remove(&k)?))).collect();
        for (at, wave) in were.iter().filter(|(at, _)| *at > permutation) {
            replaced.insert((map.clone(), *id, range, at - 1), wave.clone());
        }
        were
    }

    /// Take `permutation` is back in, and it and those after it are heard as
    /// they `were`.
    pub(super) fn replaced_back(&mut self, (map, id): &(String, TagId), range: usize, permutation: usize, were: &[(usize, Arc<Wave>)]) {
        let replaced = &mut self.audition.replaced;
        replaced.retain(|k, _| (&k.0, k.1, k.2) != (map, *id, range) || k.3 < permutation);
        replaced.extend(were.iter().map(|(at, wave)| ((map.clone(), *id, range, *at), wave.clone())));
    }

    /// [`Self::sound_replace`] with audio that is in no file yet: a mix.
    /// The other takes stay as an earlier replacement in the package left
    /// them, else as the map has them. One past the last of its range is a
    /// take more, as loud as the range's first.
    pub fn sound_replace_with(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        new: NewTake,
        package: Option<&str>,
    ) -> Result<Replaced, String> {
        self.sound_replace_takes(id, range, permutation, vec![(new.wave, new.edits)], new.placing, package)
    }

    /// Replace or append a contiguous run of takes with one raw patch.
    pub(super) fn sound_replace_takes(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        new: Vec<(Wave, Vec<Edit>)>,
        placing: Option<Placing>,
        package: Option<&str>,
    ) -> Result<Replaced, String> {
        if new.is_empty() {
            return Err("Choose at least one take".into());
        }
        let info = self.sound_info(id).map_err(|e| e.to_string())?;
        let counts: Vec<usize> = info.ranges.iter().map(Vec::len).collect();
        if range >= counts.len() {
            return Err(format!("range {range}: the sound has {} pitch ranges", counts.len()));
        }
        if counts[0] == 0 {
            return Err("the sound's first pitch range has no takes, which a replacement cannot write".into());
        }
        let mut has = self.sound_takes_with(id, &self.patch_package(package))?;
        if permutation > has[range] {
            return Err(format!("permutation {permutation}: pitch range {range} of the sound has {}, so {0} is the next", has[range]));
        }
        let after = permutation.checked_add(new.len()).ok_or("There are too many takes")?;
        has[range] = has[range].max(after);
        // Every take, range by range.
        let places: Vec<Place> = has.iter().enumerate().flat_map(|(r, n)| (0..*n).map(move |i| (r, i))).collect();
        let tag = super::edit_lines::tag_ref(self.shown_tags(), id).ok_or("the sound has no path in this map")?;
        let path = tag.split_once(':').map_or(tag.as_str(), |(_, p)| p).to_owned();
        let leaf = path.rsplit('\\').next().unwrap_or(&path).to_owned();
        let audition = new.iter().map(|(wave, edits)| {
            let trimmed = sound_edit::render(wave, edits).map_err(|e| e.to_string())?;
            ::workspace::import::encode(&::workspace::import::Clip {
                channels: trimmed.channels, rate: trimmed.rate, pcm: trimmed.pcm.clone(),
            })?;
            Ok(trimmed)
        }).collect::<Result<Vec<_>, String>>()?;
        let (pkg, dir) = self.package_dir_for(package)?;
        let stem = stem_of(&tag, &leaf, &self.patches_read(&pkg)?);
        let (earlier, said) = written(&dir, &stem, &counts).unzip();
        // The first take has the say of what the sound is. Another adds to it.
        let placing = match (placing, said) {
            (Some(new), Some(said)) if (range, permutation) != (0, 0) => new.over(said),
            (new, said) => new.or(said).unwrap_or_default(),
        };
        let speaks = match placing.class.as_deref() {
            Some(class) => self.sound_class_speaks(::workspace::import::class_of(class)?),
            None => self.sound_speaks(id),
        };
        // Every take, with the selected ones replaced.
        let mut takes = Vec::new();
        let mut mouth_ticks_new = None;
        for (r, i) in places {
            // One that is added has none of the map's to go by.
            let own = info.ranges[r].get(i);
            let old_mouth = match own {
                Some(_) => self.sound_mouth(id, r, i).map_err(|e| e.to_string())?,
                None => None,
            };
            let settings = |edits, mouth: Vec<u8>| Permutation {
                gain_db: own.or(info.ranges[r].first()).map_or(0.0, |p| f64::from(p.gain_db)),
                skip_fraction: own.map_or(0.0, |p| f64::from(p.skip_fraction)),
                edits,
                mouth: mouth.into(),
                range: r,
                ..Permutation::new(&take_file(&stem, r, i))
            };
            takes.push(if r == range && (permutation..after).contains(&i) {
                let offset = i - permutation;
                let trimmed = &audition[offset];
                let (wave, edits) = &new[offset];
                let curve = match old_mouth.is_some() || speaks {
                    true => {
                        let ticks = mouth_ticks(trimmed.duration_ms()).max(1);
                        let opts = AutoOptions { gain: 1.0, smoothing: 0.3, phonemes: true };
                        let auto = lipsync::auto(trimmed, ticks, &opts)?;
                        if offset == 0 {
                            mouth_ticks_new = Some(auto.curve.len());
                        }
                        auto.curve
                    }
                    false => Vec::new(),
                };
                (wave.clone(), settings(edits.clone(), curve))
            } else if let Some(take) = earlier.as_ref().and_then(|e: &BTreeMap<Place, (Wave, Permutation)>| e.get(&(r, i))) {
                take.clone()
            } else {
                let clip = self
                    .sound_clip(id, r, i)
                    .map_err(|e| format!("permutation {i} of pitch range {r} does not decode, so it cannot be kept: {e}"))?;
                (wave_of(&clip), settings(Vec::new(), old_mouth.map(|m| m.to_vec()).unwrap_or_default()))
            });
        }
        let names: Vec<String> = takes.iter().map(|(_, p)| p.file.clone()).collect();
        let sidecar = ::workspace::import::sidecar_path(&names[0]);
        let own = &takes[0].1;
        let before = hostfs::read_to_string(dir.join(&sidecar)).ok();
        let subtitle = before.and_then(|text| SoundDoc::from_yaml(&text).ok()?.subtitle);
        let doc = SoundDoc {
            replace: true,
            class: placing.class,
            distance: placing.distance,
            pitch_cents: placing.pitch_cents,
            volume_db: placing.volume_db,
            format: placing.format,
            edits: own.edits.clone(),
            mouth: own.mouth.clone(),
            permutations: takes[1..].iter().map(|(_, p)| p.clone()).collect(),
            subtitle,
        };
        doc.check()?;
        if let Some(class) = &doc.class {
            ::workspace::import::class_of(class)?;
        }
        let mut puts = Puts::new(&dir);
        let mut files = Vec::new();
        for (name, (wave, _)) in names.iter().zip(&takes) {
            puts.file(name, &wave.to_wav())?;
            files.push(name.clone());
        }
        puts.file(&sidecar, doc.to_yaml().as_bytes())?;
        files.push(sidecar.clone());
        let items: Vec<_> = std::iter::once(sidecar)
            .chain(names[1..].iter().cloned())
            .map(|s| (content::package::Kind::Data, s, None))
            .collect();
        let data = self.data_root();
        puts.items(&data, &pkg, &items)?;
        let patch = Patch {
            id: String::new(),
            label: Some(replace_label(&tag)),
            tag: tag.clone(),
            maps: self.default_maps(&tag),
            on: true,
            block: Vec::new(),
            set: Vec::new(),
            raw: Some(RawOp {
                image: None,
                source: names[0].clone(),
                inputs: Vec::new(),
                was: None,
            }),
            new: None,
            take: None,
        };
        let mut made = String::new();
        self.patches_edit_with(&pkg, puts, |list| {
            made = patches_replace(list, |p| p.tag == tag && p.raw.is_some(), vec![patch]).remove(0);
            Ok(())
        })?;
        // What is given to the sound's own audio is in these files now.
        self.mouths_leave(&pkg, &path)?;
        #[cfg(feature = "native")]
        self.play_sound_saved(&pkg);
        let key = self.sound_key(id);
        let duration_ms = audition[0].duration_ms();
        for (offset, wave) in audition.into_iter().enumerate() {
            self.audition.replaced.insert((key.0.clone(), key.1, range, permutation + offset), Arc::new(wave));
        }
        Ok(Replaced {
            package: pkg,
            patch: made,
            files,
            file: take_file(&stem, range, permutation),
            permutations: takes.len(),
            duration_ms,
            mouth_ticks: mouth_ticks_new,
        })
    }
}

#[cfg(test)]
#[path = "sound_replace_tests.rs"]
mod tests;
