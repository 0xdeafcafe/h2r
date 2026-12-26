//! The sounds a cinematic's sound projects are in a map: each project of the
//! package played through, and the stretch of it a clip has taken out, as
//! loud as the clip is.
use std::collections::BTreeMap;

use cine_edit::doc::Mixed;
use cine_edit::timeline::RATE;
use sound_edit::mixdown::{Output, mixdown};
use sound_edit::{Pool, Project, SoundDoc, Wave, flac};

use super::Files;
use crate::import::{Clip, class_of, sidecar_path};

/// The class of a mix with no `<name>.mix.sound.yaml` that names another.
const CLASS: &str = "scripted_cinematic_foley";

/// A sound ready to go in a map.
pub(super) struct Made {
    pub tag: String,
    pub clip: Clip,
    pub class: u8,
    /// What its listener should know of it.
    pub note: Option<String>,
}

fn text<'a>(files: &'a Files, file: &str) -> Result<Option<&'a str>, String> {
    let Some(bytes) = files.get(file) else {
        return Ok(None);
    };
    let text = std::str::from_utf8(bytes).map_err(|e| format!("{file}: {e}"))?;
    Ok(Some(text))
}

fn wave(bytes: &[u8]) -> Result<Wave, String> {
    if flac::is_flac(bytes) {
        return flac::decode(bytes);
    }
    let clip = crate::sound::read_clip(bytes)?;
    Ok(Wave {
        channels: clip.channels,
        rate: clip.rate,
        pcm: clip.pcm,
    })
}

/// The project in `file` with its sounds, each a file of the package by its
/// path, or by its path from the project's folder. Every sound that isn't
/// there is in the error.
fn open(file: &str, files: &Files) -> Result<(Project, Pool), Vec<String>> {
    let one = |why: String| vec![why];
    let source = text(files, file).map_err(one)?;
    let source =
        source.ok_or_else(|| vec![format!("the package has no sound project {file:?}")])?;
    let project = Project::from_yaml(source).map_err(|e| vec![format!("{file}: {e}")])?;
    let folder = file.rsplit_once('/').map_or("", |(folder, _)| folder);
    let (mut pool, mut problems) = (Pool::new(), Vec::new());
    for key in project.used_sources() {
        let Some(source) = project.sources.get(key) else {
            continue;
        };
        let beside = format!("{folder}/{}", source.file);
        let found = files.get(&source.file).or_else(|| files.get(&beside));
        let Some(bytes) = found else {
            problems.push(format!(
                "the package has no file {:?}, which {file} plays",
                source.file
            ));
            continue;
        };
        let loaded = wave(bytes).and_then(|w| pool.load(&project, key, &w));
        if let Err(why) = loaded {
            problems.push(format!("{file}: {}: {why}", source.file));
        }
    }
    if problems.is_empty() {
        Ok((project, pool))
    } else {
        Err(problems)
    }
}

/// The class the mix's sidecar names, as a `sound` item's does.
fn class(file: &str, files: &Files) -> Result<u8, String> {
    let sidecar = sidecar_path(file);
    let doc = text(files, &sidecar)?.map(SoundDoc::from_yaml);
    let doc = doc.transpose().map_err(|e| format!("{sidecar}: {e}"))?;
    let name = doc.and_then(|d| d.class);
    class_of(name.as_deref().unwrap_or(CLASS)).map_err(|e| format!("{sidecar}: {e}"))
}

/// The stretch of `whole` that `sound` plays, and how many of its samples
/// were too loud. None when the mix is over before it starts.
fn cut(whole: &Wave, sound: &Mixed) -> Option<(Clip, usize)> {
    let channels = usize::from(whole.channels);
    let rate = f64::from(whole.rate);
    let a_tick = rate / f64::from(RATE);
    let last = sound.gains.len().checked_sub(1)?;
    let first = (sound.from * rate).round() as usize;
    let len = (last as f64 * a_tick).round() as usize;
    let rest = whole.pcm.get(first.checked_mul(channels)?..)?;
    let mut over = 0;
    let mut pcm = Vec::with_capacity(rest.len().min(len * channels));
    for (i, frame) in rest.chunks_exact(channels).take(len).enumerate() {
        let at = i as f64 / a_tick;
        let tick = (at as usize).min(last);
        let (a, b) = (sound.gains[tick], sound.gains[(tick + 1).min(last)]);
        let gain = a + (b - a) * at.fract();
        for &s in frame {
            let v = (f64::from(s) * gain).round();
            if !(-32768.0..=32767.0).contains(&v) {
                over += 1;
            }
            pcm.push(v.clamp(-32768.0, 32767.0) as i16);
        }
    }
    let clip = Clip {
        channels: whole.channels,
        rate: whole.rate,
        pcm,
    };
    (!clip.pcm.is_empty()).then_some((clip, over))
}

/// The sounds `sounds` are, from the projects in `files`. Everything that
/// stands in the way is named at once.
pub(super) fn made(sounds: &[Mixed], files: &Files) -> Result<Vec<Made>, Vec<String>> {
    // Each project is played once, however many clips take from it.
    let mut played = BTreeMap::new();
    let mut problems = Vec::new();
    for sound in sounds {
        let file = sound.file();
        if played.contains_key(&file) {
            continue;
        }
        let done = play(&file, files);
        let done = done.map_err(|why| problems.extend(why)).ok();
        played.insert(file, done);
    }
    let mut out = Vec::new();
    for sound in sounds {
        let file = sound.file();
        let Some(Some((whole, clipped, class))) = played.get(&file) else {
            continue;
        };
        let Some((clip, over)) = cut(whole, sound) else {
            problems.push(format!(
                "{file} is over before the {:.2} seconds in a clip starts at",
                sound.from
            ));
            continue;
        };
        let loud = clipped + over;
        out.push(Made {
            tag: sound.tag.clone(),
            clip,
            class: *class,
            note: (loud > 0)
                .then(|| format!("{file} is too loud: {loud} samples were cut to what fits")),
        });
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(problems)
    }
}

/// All of a project, how many samples were too loud, and its class.
fn play(file: &str, files: &Files) -> Result<(Wave, usize, u8), Vec<String>> {
    let (project, pool) = open(file, files)?;
    let class = class(file, files).map_err(|why| vec![why])?;
    let mix = mixdown(&project, &pool, None, &Output::default())
        .map_err(|e| vec![format!("{file}: {e}")])?;
    Ok((mix.wave, mix.clipped, class))
}

/// Whether the projects open and their sounds are all there, without playing
/// them through.
pub(super) fn check(sounds: &[Mixed], files: &Files) -> Result<(), String> {
    let mut projects: Vec<String> = sounds.iter().map(Mixed::file).collect();
    projects.sort();
    projects.dedup();
    let mut problems = Vec::new();
    for file in &projects {
        if let Err(why) = open(file, files) {
            problems.extend(why);
        }
        if let Err(why) = class(file, files) {
            problems.push(why);
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}
