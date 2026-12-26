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
//! ```
//!
//! The replaced permutation is the imported file, kept whole, with a trim
//! to `start_ms`..`end_ms` in the sidecar; the others are the map's audio,
//! decoded (so a codec stream needs the source's executable, like playing
//! it), with their gain and skip fraction. A voiced permutation keeps its
//! mouth curve; a replaced voiced one gets a new curve at its new length
//! from `sound_edit::lipsync::auto`. A sound with more than one pitch range
//! is refused by name: the builder writes one.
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
use super::lipsync::wave_of;
use super::music::write_file;

/// What [`App::sound_replace`] wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Replaced {
    pub package: String,
    /// The `raw` patch's id.
    pub patch: String,
    /// The files written into the package.
    pub files: Vec<String>,
    pub permutations: usize,
    /// The new permutation's length, ms, after the trim.
    pub duration_ms: u64,
    /// Ticks of the new mouth curve; none for an unvoiced permutation.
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
        let info = self.sound_info(id).map_err(|e| e.to_string())?;
        if info.ranges.len() != 1 {
            return Err(format!(
                "this sound has {} pitch ranges: a replacement writes one, so only a sound of one range is replaced",
                info.ranges.len()
            ));
        }
        if range != 0 {
            return Err(format!("range {range}: the sound has one, range 0"));
        }
        let perms = info.ranges[0].clone();
        if permutation >= perms.len() {
            return Err(format!("permutation {permutation}: the sound has {}", perms.len()));
        }
        let tag = super::edit_lines::tag_ref(self.shown_tags(), id).ok_or("the sound has no path in this map")?;
        let path = tag.split_once(':').map_or(tag.as_str(), |(_, p)| p).to_owned();
        let leaf = path.rsplit('\\').next().unwrap_or(&path).to_owned();
        let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let new = Wave::from_audio(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        let edits: Vec<Edit> = trim(start_ms, end_ms, new.duration_ms() as f64)?.into_iter().collect();
        let trimmed = sound_edit::render(&new, &edits).map_err(|e| e.to_string())?;
        ::workspace::import::encode(&::workspace::import::Clip {
            channels: trimmed.channels,
            rate: trimmed.rate,
            pcm: trimmed.pcm.clone(),
        })
        .map_err(|e| format!("{}: {e}", file.display()))?;
        // Every permutation's samples and mouth, the replaced one new.
        let mut waves = Vec::new();
        let mut mouths = Vec::new();
        let mut mouth_ticks_new = None;
        for i in 0..perms.len() {
            let old_mouth = self.sound_mouth(id, 0, i).map_err(|e| e.to_string())?;
            if i == permutation {
                waves.push(new.clone());
                let curve = match old_mouth {
                    Some(_) => {
                        let ticks = mouth_ticks(trimmed.duration_ms()).max(1);
                        let opts = AutoOptions { gain: 1.0, smoothing: 0.3, phonemes: true };
                        let auto = lipsync::auto(&trimmed, ticks, &opts)?;
                        mouth_ticks_new = Some(auto.curve.len());
                        auto.curve
                    }
                    None => Vec::new(),
                };
                mouths.push(curve);
            } else {
                let clip = self
                    .sound_clip(id, 0, i)
                    .map_err(|e| format!("permutation {i} does not decode, so it cannot be kept: {e}"))?;
                waves.push(wave_of(&clip));
                mouths.push(old_mouth.map(|m| m.to_vec()).unwrap_or_default());
            }
        }
        let (pkg, dir) = self.package_dir_for(package)?;
        let stem = format!("sources/sounds/{leaf}/{leaf}");
        let names: Vec<String> = (0..waves.len()).map(|i| format!("{stem}-{i}.wav")).collect();
        let sidecar = ::workspace::import::sidecar_path(&names[0]);
        let own_edits = |i: usize| if i == permutation { edits.clone() } else { Vec::new() };
        let doc = SoundDoc {
            replace: true,
            edits: own_edits(0),
            mouth: mouths[0].clone().into(),
            permutations: (1..waves.len())
                .map(|i| Permutation {
                    file: names[i].clone(),
                    weight: 1.0,
                    gain_db: f64::from(perms[i].gain_db),
                    skip_fraction: f64::from(perms[i].skip_fraction),
                    edits: own_edits(i),
                    mouth: mouths[i].clone().into(),
                })
                .collect(),
            ..SoundDoc::default()
        };
        let mut files = Vec::new();
        for (name, wave) in names.iter().zip(&waves) {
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
            permutations: waves.len(),
            duration_ms,
            mouth_ticks: mouth_ticks_new,
        })
    }
}

#[cfg(test)]
#[path = "sound_replace_tests.rs"]
mod tests;
