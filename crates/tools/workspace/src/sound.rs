//! The `sound` and `data` builders.
//!
//! A `sound` item is a 16-bit PCM WAV clip. It is checked here (a clip the
//! feature could not play is refused by name at `h2 package check`). With no
//! `tag` it adds nothing to a map: the feature that plays it reads the file
//! from the package, as the Pogo Stick's clips do
//! (`crates/extensions/game-superbounce/src/pogo_sound.rs`). With a `tag` it is written
//! as a `snd!` of that path: resampled, encoded as Xbox ADPCM and merged into
//! the map's gestalt ([`crate::import`]), in its sound class (the `class` of its sidecar, `<source>.sound.yaml`, a
//! `data` item beside it; the default of [`crate::import::DEFAULT_CLASS`] with
//! none). The sidecar's `edits` (`sound-edit`) are applied to the decoded
//! WAV first; the WAV file is never rewritten. With `replace: true` in the
//! sidecar the item writes over the map's `snd!` at `tag` in place
//! ([`crate::import::replace`]); a `raw` patch of a `snd!` lowers to such an
//! item. Either way the WAV is the first permutation and the sidecar's
//! `permutations` the others, each with its gain, skip fraction and mouth
//! curve, and written over a sound of the map also its pitch range. The
//! sidecar's `distance` and `pitch_cents` are written into the sound's own
//! playback row either way ([`Heard`]). Its `subtitle` is shown where the
//! map's scripts play the sound ([`crate::cinematic::subtitle`]).
//!
//! An item whose source is a `.mouth.yaml` gives takes of the map's sound at
//! `tag` a mouth and leaves its audio alone ([`crate::import::give_mouths`]);
//! a `raw` patch of a `snd!` lowers to one too, by its source.
//!
//! A `data` item is any file, which adds no tag: a feature reads it (the
//! Pogo's pose set) or another builder reads it beside its source (a
//! model's atlas).
use crate::build::{Cx, Failure};
use crate::builders::Job;
use crate::import::{Clip, Heard};

/// What a WAV file says about its clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wav {
    pub channels: u16,
    pub rate: u32,
    pub frames: u32,
}

fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn half(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

/// A 16-bit PCM WAV's format and length, or why it is not one.
#[cfg(test)]
pub fn read_wav(bytes: &[u8]) -> Result<Wav, String> {
    parse(bytes).map(|(w, _)| w)
}

/// A 16-bit PCM WAV's samples, interleaved, with its format.
pub fn read_clip(bytes: &[u8]) -> Result<Clip, String> {
    let (wav, data) = parse(bytes)?;
    Ok(Clip {
        channels: wav.channels,
        rate: wav.rate,
        pcm: data
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect(),
    })
}

/// The format, and the bytes of the data chunk's whole frames.
fn parse(bytes: &[u8]) -> Result<(Wav, &[u8]), String> {
    if bytes.starts_with(b"version https://git-lfs") {
        return Err("a Git LFS pointer: run `git lfs pull`".into());
    }
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err("not a RIFF WAVE file".into());
    }
    let mut fmt = None;
    let mut data = None;
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = word(bytes, at + 4).ok_or("a chunk with no length")? as usize;
        let body = at + 8;
        match id {
            b"fmt " => fmt = Some(body),
            b"data" => {
                data = Some((body, len.min(bytes.len().saturating_sub(body))));
            }
            _ => {}
        }
        at = body.saturating_add(len).saturating_add(len & 1);
    }
    let f = fmt.ok_or("no fmt chunk")?;
    let (tag, channels, rate, bits) = (
        half(bytes, f).ok_or("a short fmt chunk")?,
        half(bytes, f + 2).ok_or("a short fmt chunk")?,
        word(bytes, f + 4).ok_or("a short fmt chunk")?,
        half(bytes, f + 14).ok_or("a short fmt chunk")?,
    );
    if tag != 1 || bits != 16 {
        return Err(format!("format {tag}, {bits} bits: a clip is 16-bit PCM"));
    }
    if !(1..=2).contains(&channels) || rate == 0 {
        return Err(format!("{channels} channels at {rate} Hz"));
    }
    let (start, len) = data.ok_or("no data chunk")?;
    let width = 2 * usize::from(channels);
    let frames = len / width;
    if frames == 0 {
        return Err("the clip is empty".into());
    }
    Ok((
        Wav {
            channels,
            rate,
            frames: frames as u32,
        },
        &bytes[start..start + frames * width],
    ))
}

/// The path an item writes a `snd!` at, if it names one.
fn path_of<'a>(job: &Job<'a>) -> Option<&'a str> {
    job.item.tag.as_deref().filter(|t| !t.is_empty())
}

/// The item's sidecar (`<source>.sound.yaml`, a `data` item of the
/// package): its class and its edit list; empty with none.
pub(crate) fn doc_of(job: &Job<'_>) -> Result<sound_edit::SoundDoc, String> {
    let Some(source) = job.item.source.as_deref() else {
        return Ok(Default::default());
    };
    let name = crate::import::sidecar_path(source);
    let Some(bytes) = job.files.get(&name) else {
        return Ok(Default::default());
    };
    let text = std::str::from_utf8(bytes).map_err(|e| format!("{name}: {e}"))?;
    sound_edit::SoundDoc::from_yaml(text).map_err(|e| format!("{name}: {e}"))
}

/// The mouths a `.mouth.yaml` source gives, or none for a clip.
pub(crate) fn mouths_of(job: &Job<'_>) -> Result<Option<sound_edit::Mouths>, String> {
    let named = job.item.source.as_deref().is_some_and(|s| s.ends_with(sound_edit::mouths::EXTENSION));
    if !named {
        return Ok(None);
    }
    let text = std::str::from_utf8(job.source).map_err(|e| e.to_string())?;
    sound_edit::Mouths::from_yaml(text).map(Some)
}

/// The sound class the item's sidecar names, else the default.
fn class_of(doc: &sound_edit::SoundDoc) -> Result<u8, String> {
    match &doc.class {
        None => Ok(crate::import::DEFAULT_CLASS),
        Some(c) => crate::import::class_of(c).map_err(|e| format!("class: {e}")),
    }
}

/// The item's WAV through the sidecar's edit list. The file is not
/// changed: the edits are applied to the decoded samples.
fn edited(clip: Clip, doc: &sound_edit::SoundDoc) -> Result<Clip, String> {
    through(clip, &doc.edits)
}

/// `clip` through `edits`.
fn through(clip: Clip, edits: &[sound_edit::Edit]) -> Result<Clip, String> {
    if edits.is_empty() {
        return Ok(clip);
    }
    let wave = sound_edit::Wave {
        channels: clip.channels,
        rate: clip.rate,
        pcm: clip.pcm,
    };
    let wave = sound_edit::render(&wave, edits).map_err(|e| e.to_string())?;
    Ok(Clip {
        channels: wave.channels,
        rate: wave.rate,
        pcm: wave.pcm,
    })
}

/// How many mouth ticks `clip` lasts.
fn ticks(clip: &Clip) -> usize {
    sound_edit::lipsync::ticks(clip.pcm.len() / usize::from(clip.channels.max(1)), clip.rate)
}

/// The file name of `path` without its folder and extension.
fn stem(path: &str) -> String {
    let leaf = path.rsplit('/').next().unwrap_or(path);
    leaf.rsplit_once('.').map_or(leaf, |(s, _)| s).to_owned()
}

/// The permutations an item writes: the source WAV (already
/// edited) first, then each of the sidecar's `permutations`, each through
/// its own edits, with its gain, skip fraction and mouth curve.
fn parts_of(
    job: &Job<'_>,
    doc: &sound_edit::SoundDoc,
    first: Clip,
) -> Result<Vec<crate::import::Part>, String> {
    let source = job.item.source.as_deref().unwrap_or_default();
    let mut parts = vec![crate::import::Part {
        name: stem(source),
        range: 0,
        mouth: doc.mouth.bytes(ticks(&first)),
        clip: first,
        gain_db: 0.0,
        skip_fraction: 0.0,
    }];
    for p in &doc.permutations {
        let bytes = job
            .files
            .get(&p.file)
            .ok_or_else(|| format!("permutation {}: the file is not an item of the package", p.file))?;
        let clip = read_clip(bytes).map_err(|e| format!("{}: {e}", p.file))?;
        let clip = through(clip, &p.edits).map_err(|e| format!("{}: {e}", p.file))?;
        parts.push(crate::import::Part {
            name: stem(&p.file),
            range: p.range,
            mouth: p.mouth.bytes(ticks(&clip)),
            clip,
            gain_db: p.gain_db,
            skip_fraction: p.skip_fraction,
        });
    }
    Ok(parts)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    if mouths_of(job)?.is_some() {
        return match path_of(job) {
            Some(_) => Ok(()),
            None => Err("tag: the sound the mouths are for".to_owned().into()),
        };
    }
    let clip = read_clip(job.source)?;
    if path_of(job).is_some() {
        let doc = doc_of(job)?;
        class_of(&doc)?;
        let clip = edited(clip, &doc)?;
        for part in parts_of(job, &doc, clip)? {
            crate::import::encode(&part.clip).map_err(|e| format!("{}: {e}", part.name))?;
        }
    } else {
        // A clip a feature plays: its edits still have to apply.
        edited(clip, &doc_of(job)?)?;
    }
    Ok(())
}

/// An item with no `tag` adds nothing: the feature reads the clip from the
/// package. With one, the clip is edited, then written as a `snd!` and its
/// gestalt rows.
pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    if let (Some(mouths), Some(path)) = (mouths_of(job)?, path_of(job)) {
        return crate::import::give_mouths(cx, path, &mouths).map_err(Failure::from);
    }
    let clip = read_clip(job.source)?;
    match path_of(job) {
        None => Ok(()),
        Some(path) => {
            let doc = doc_of(job)?;
            let class = class_of(&doc)?;
            let clip = edited(clip, &doc)?;
            let parts = parts_of(job, &doc, clip)?;
            if doc.replace {
                // Over the map's sound in place: it keeps its own class
                // unless the sidecar names one.
                let class = doc.class.is_some().then_some(class);
                crate::import::replace(cx, path, &parts, class, Heard::of(&doc))?;
            } else {
                crate::import::install(cx, path, &parts, class, Heard::of(&doc))?;
            }
            if let Some(text) = &doc.subtitle {
                crate::cinematic::subtitle::show(cx, path, text)?;
            }
            Ok(())
        }
    }
}

pub fn data_check(job: &Job<'_>) -> Result<(), Failure> {
    if job.item.source.as_deref() == Some(crate::controls::FILE) {
        crate::controls::decode(&job.item.maps, job.source)?;
    }
    Ok(())
}

/// Adds nothing: the file is for a feature, or another item.
pub fn data_apply(_: &mut Cx<'_>, _: &Job<'_>) -> Result<(), Failure> {
    Ok(())
}
