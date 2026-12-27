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
//! range of the sound is written, each with the pitches it plays.
//!
//! The replacement plays here at once ([`App::sound_replacement`]); a
//! paired game hears it after the package builds (`game.preview` with
//! `what: "sound"` on the built map).
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ::workspace::patches::{self, Patch, RawOp};
use map::TagId;
use sound_edit::lipsync::{self, AutoOptions};
use sound_edit::{Edit, Permutation, SoundDoc, Wave};

use super::App;
use super::audition::wave_of;
use super::music::write_file;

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
}

impl Placing {
    /// It, with what it leaves out as `said` has it.
    pub(super) fn over(self, said: Placing) -> Placing {
        Placing {
            class: self.class.or(said.class),
            distance: self.distance.or(said.distance),
            pitch_cents: self.pitch_cents.or(said.pitch_cents),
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

/// The takes an earlier replacement wrote at `stem`, each its file's audio
/// and its settings, and what it said of the sound; none when there is no
/// whole one with a take for each of `ranges`, the pitch range of each.
fn written(dir: &Path, stem: &str, ranges: &[usize]) -> Option<(Vec<(Wave, Permutation)>, Placing)> {
    let first = format!("{stem}-0.wav");
    let text = std::fs::read_to_string(dir.join(::workspace::import::sidecar_path(&first))).ok()?;
    let doc = SoundDoc::from_yaml(&text).ok().filter(|d| d.replace)?;
    let has = std::iter::once(0).chain(doc.permutations.iter().map(|p| p.range));
    if !has.eq(ranges.iter().copied()) {
        return None;
    }
    let own = Permutation { edits: doc.edits, mouth: doc.mouth, ..Permutation::new(&first) };
    let takes = std::iter::once(own)
        .chain(doc.permutations)
        .map(|p| {
            let bytes = std::fs::read(dir.join(&p.file)).ok()?;
            Some((Wave::from_wav(&bytes).ok()?, p))
        })
        .collect::<Option<Vec<_>>>()?;
    Some((takes, Placing { class: doc.class, distance: doc.distance, pitch_cents: doc.pitch_cents }))
}

/// The folder of the package `pkg` under the data folder `data`; `scratch`
/// is made when missing.
pub(super) fn package_dir_in(data: &Path, pkg: &str) -> Result<PathBuf, String> {
    let refusal = |e: super::assets::CopyRefusal| match e {
        super::assets::CopyRefusal::Params(m)
        | super::assets::CopyRefusal::Refused(m)
        | super::assets::CopyRefusal::Failed(m) => m,
    };
    if pkg == super::patch_store::SCRATCH {
        super::package_doc::ensure_unsorted(data).map_err(|e| e.to_string())?;
    }
    super::sound_import::package_dir(data, pkg).map_err(refusal)
}

impl App {
    /// The package `package` names (the write target, else `scratch`, made
    /// when missing) and its folder.
    pub(super) fn package_dir_for(&mut self, package: Option<&str>) -> Result<(String, PathBuf), String> {
        let pkg = self.patch_package(package);
        let dir = package_dir_in(&self.data_root(), &pkg)?;
        Ok((pkg, dir))
    }

    /// The last replacement of permutation `permutation` of range `range`
    /// of `id` made here, after its trim.
    pub fn sound_replacement(&self, id: TagId, range: usize, permutation: usize) -> Option<Arc<Wave>> {
        let (map, id) = self.sound_key(id);
        self.audition.music.replaced.get(&(map, id, range, permutation)).cloned()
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
        let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let wave = Wave::from_audio(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        let edits: Vec<Edit> = trim(start_ms, end_ms, wave.duration_ms() as f64)?.into_iter().collect();
        self.sound_replace_with(id, range, permutation, NewTake { wave, edits, placing: None }, package)
            .map_err(|e| format!("{}: {e}", file.display()))
    }

    /// [`Self::sound_replace`] with audio that is in no file yet: a mix.
    /// The other takes stay as an earlier replacement in the package left
    /// them, else as the map has them.
    pub fn sound_replace_with(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        new: NewTake,
        package: Option<&str>,
    ) -> Result<Replaced, String> {
        let info = self.sound_info(id).map_err(|e| e.to_string())?;
        let takes = info.ranges.get(range).map(Vec::len).ok_or_else(|| format!("range {range}: the sound has {} pitch ranges", info.ranges.len()))?;
        if permutation >= takes {
            return Err(format!("permutation {permutation}: pitch range {range} of the sound has {takes}"));
        }
        // Every take, range by range: its range, its place in it and what
        // the map says of it.
        let perms: Vec<_> = info
            .ranges
            .into_iter()
            .enumerate()
            .flat_map(|(r, takes)| takes.into_iter().enumerate().map(move |(i, perm)| (r, i, perm)))
            .collect();
        if perms.first().is_none_or(|(r, i, _)| (*r, *i) != (0, 0)) {
            return Err("the sound's first pitch range has no takes, which a replacement cannot write".into());
        }
        let ranges: Vec<usize> = perms.iter().map(|(r, ..)| *r).collect();
        let tag = super::edit_lines::tag_ref(self.shown_tags(), id).ok_or("the sound has no path in this map")?;
        let path = tag.split_once(':').map_or(tag.as_str(), |(_, p)| p).to_owned();
        let leaf = path.rsplit('\\').next().unwrap_or(&path).to_owned();
        let trimmed = sound_edit::render(&new.wave, &new.edits).map_err(|e| e.to_string())?;
        ::workspace::import::encode(&::workspace::import::Clip {
            channels: trimmed.channels,
            rate: trimmed.rate,
            pcm: trimmed.pcm.clone(),
        })
        .map_err(|e| e.to_string())?;
        let (pkg, dir) = self.package_dir_for(package)?;
        let stem = stem_of(&tag, &leaf, &self.patches_read(&pkg)?);
        let (earlier, said) = written(&dir, &stem, &ranges).unzip();
        // The first take has the say of what the sound is. Another adds to it.
        let placing = match (new.placing, said) {
            (Some(new), Some(said)) if (range, permutation) != (0, 0) => new.over(said),
            (new, said) => new.or(said).unwrap_or_default(),
        };
        let speaks = match placing.class.as_deref() {
            Some(class) => self.sound_class_speaks(::workspace::import::class_of(class)?),
            None => self.sound_speaks(id),
        };
        // Every take, the replaced one new.
        let mut takes = Vec::new();
        let mut mouth_ticks_new = None;
        for (at, (r, i, perm)) in perms.iter().enumerate() {
            let (r, i) = (*r, *i);
            let old_mouth = self.sound_mouth(id, r, i).map_err(|e| e.to_string())?;
            let settings = |edits, mouth: Vec<u8>| Permutation {
                gain_db: f64::from(perm.gain_db),
                skip_fraction: f64::from(perm.skip_fraction),
                edits,
                mouth: mouth.into(),
                range: r,
                ..Permutation::new(&take_file(&stem, r, i))
            };
            takes.push(if (r, i) == (range, permutation) {
                let curve = match old_mouth.is_some() || speaks {
                    true => {
                        let ticks = mouth_ticks(trimmed.duration_ms()).max(1);
                        let opts = AutoOptions { gain: 1.0, smoothing: 0.3, phonemes: true };
                        let auto = lipsync::auto(&trimmed, ticks, &opts)?;
                        mouth_ticks_new = Some(auto.curve.len());
                        auto.curve
                    }
                    false => Vec::new(),
                };
                (new.wave.clone(), settings(new.edits.clone(), curve))
            } else if let Some(take) = earlier.as_ref().and_then(|e: &Vec<(Wave, Permutation)>| e.get(at)) {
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
        let before = std::fs::read_to_string(dir.join(&sidecar)).ok();
        let subtitle = before.and_then(|text| SoundDoc::from_yaml(&text).ok()?.subtitle);
        let doc = SoundDoc {
            replace: true,
            class: placing.class,
            distance: placing.distance,
            pitch_cents: placing.pitch_cents,
            edits: own.edits.clone(),
            mouth: own.mouth.clone(),
            permutations: takes[1..].iter().map(|(_, p)| p.clone()).collect(),
            subtitle,
        };
        doc.check()?;
        if let Some(class) = &doc.class {
            ::workspace::import::class_of(class)?;
        }
        let mut files = Vec::new();
        for (name, (wave, _)) in names.iter().zip(&takes) {
            write_file(&dir, name, &wave.to_wav())?;
            files.push(name.clone());
        }
        write_file(&dir, &sidecar, doc.to_yaml().as_bytes())?;
        files.push(sidecar.clone());
        let items: Vec<_> = std::iter::once(sidecar)
            .chain(names[1..].iter().cloned())
            .map(|s| (content::package::Kind::Data, s, None))
            .collect();
        let data = self.data_root();
        super::package_doc::ensure_items(&data, &pkg, &items).map_err(|e| e.to_string())?;
        let label = replace_label(&tag);
        let maps = self.default_maps(&tag);
        let mut made = String::new();
        self.patches_edit(&pkg, |list| {
            list.retain(|p| !(p.tag == tag && p.raw.is_some()));
            made = patches::next_id(list);
            list.push(Patch {
                id: made.clone(),
                label: Some(label.clone()),
                tag: tag.clone(),
                maps: maps.clone(),
                on: true,
                block: Vec::new(),
                set: Vec::new(),
                raw: Some(RawOp {
                    image: None,
                    source: names[0].clone(),
                    was: None,
                }),
                new: None,
                take: None,
            });
            Ok(())
        })?;
        // What is given to the sound's own audio is in these files now.
        self.mouths_leave(&pkg, &path)?;
        let key = self.sound_key(id);
        let duration_ms = trimmed.duration_ms();
        self.audition
            .music
            .replaced
            .insert((key.0, key.1, range, permutation), Arc::new(trimmed));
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
