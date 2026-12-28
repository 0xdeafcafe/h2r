//! The lines a voice has made: every take that was said, kept or not, in
//! `made.json` beside the voice's own files. A take that was not kept stays
//! here, so it is heard and kept another day (docs/apps/studio/design/voice.md,
//! "The lines"). Nothing in it is the game's: it holds what was typed and
//! what a voice made of it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::App;
use super::voices::{ANNOUNCER, ENVELOPE, envelope};
use crate::voice::{VoiceError, write_atomic};

/// The file, in the voice's folder.
pub const MADE: &str = "made.json";

/// Where a made line went.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptIn {
    pub package: String,
    pub tag: String,
}

/// One line a voice made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Made {
    pub id: u64,
    pub text: String,
    pub file: PathBuf,
    pub duration_ms: u64,
    /// Its loudness in [`ENVELOPE`] bars, 0 to 255.
    pub envelope: Vec<u8>,
    pub speed: f32,
    pub seed: u64,
    /// The real line whose way of saying it was copied.
    #[serde(default)]
    pub like: Option<String>,
    /// Who made it, by name: `This Mac`, `Fish Audio`.
    pub maker: String,
    /// When, in seconds since 1970.
    pub at: u64,
    /// The game sound its line goes beside.
    #[serde(default)]
    pub beside: Option<String>,
    #[serde(default)]
    pub kept: Option<KeptIn>,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    lines: Vec<Made>,
}

/// The lists that were read, by voice.
#[derive(Default)]
pub struct MadeLines {
    read: BTreeMap<String, Result<Vec<Made>, String>>,
}

/// What a take is recorded with.
pub(crate) struct Making<'a> {
    pub voice: &'a str,
    pub text: &'a str,
    pub speed: f32,
    pub seed: u64,
    pub like: Option<&'a str>,
    pub maker: &'a str,
    pub beside: Option<&'a str>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Where `voice` keeps its files.
    pub(crate) fn voice_dir(&self, voice: &str) -> PathBuf {
        if voice == ANNOUNCER { self.announcer_dir() } else { self.voices_dir().join(voice) }
    }

    /// The lines `voice` made, newest last, or why its list does not read.
    pub fn voice_made(&mut self, voice: &str) -> Result<&[Made], String> {
        if !self.voices.made.read.contains_key(voice) {
            let file = self.voice_dir(voice).join(MADE);
            let read = match std::fs::read(&file) {
                Ok(bytes) => serde_json::from_slice::<File>(&bytes)
                    .map(|f| f.lines)
                    .map_err(|e| format!("{}: {e}", file.display())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
                Err(e) => Err(format!("{}: {e}", file.display())),
            };
            self.voices.made.read.insert(voice.to_owned(), read);
        }
        match &self.voices.made.read[voice] {
            Ok(lines) => Ok(lines),
            Err(why) => Err(why.clone()),
        }
    }

    /// Changes `voice`'s list and writes it. A list that does not read is
    /// left as it is.
    fn change_made<T>(&mut self, voice: &str, change: impl FnOnce(&mut Vec<Made>) -> T) -> Result<T, String> {
        let mut lines = self.voice_made(voice)?.to_vec();
        let answer = change(&mut lines);
        let file = self.voice_dir(voice).join(MADE);
        let whole = File { lines };
        let text = serde_json::to_string_pretty(&whole).map_err(|e| e.to_string())? + "\n";
        write_atomic(&file, text.as_bytes()).map_err(|e| e.to_string())?;
        self.voices.made.read.insert(voice.to_owned(), Ok(whole.lines));
        Ok(answer)
    }

    /// Writes down a take that was said. The same file is the same line.
    pub(crate) fn made_add(&mut self, what: &Making<'_>, said: &super::announcer::Said) -> Result<u64, String> {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let bars = envelope(&said.pcm, ENVELOPE);
        self.change_made(what.voice, |lines| {
            let old = lines.iter().position(|m| m.file == said.file);
            let id = old.map_or_else(|| lines.iter().map(|m| m.id).max().unwrap_or(0) + 1, |i| lines[i].id);
            let kept = old.and_then(|i| lines[i].kept.clone());
            let made = Made {
                id,
                text: what.text.to_owned(),
                file: said.file.clone(),
                duration_ms: said.levels.duration_ms,
                envelope: bars,
                speed: what.speed,
                seed: what.seed,
                like: what.like.map(str::to_owned),
                maker: what.maker.to_owned(),
                at,
                beside: what.beside.map(str::to_owned),
                kept,
            };
            match old {
                Some(i) => lines[i] = made,
                None => lines.push(made),
            }
            id
        })
    }

    /// Writes down where the line in `file` was kept.
    pub(crate) fn made_kept(&mut self, voice: &str, file: &std::path::Path, kept: KeptIn) -> Result<(), String> {
        self.change_made(voice, |lines| {
            if let Some(m) = lines.iter_mut().find(|m| m.file == file) {
                m.kept = Some(kept);
            }
        })
    }

    /// The next number for another take of `text`: one no take of it has.
    pub(crate) fn next_seed(&mut self, voice: &str, text: &str) -> u64 {
        self.voice_made(voice)
            .map(|lines| lines.iter().filter(|m| m.text == text).map(|m| m.seed + 1).max().unwrap_or(0))
            .unwrap_or(0)
    }

    pub fn made_of(&mut self, voice: &str, id: u64) -> Result<Made, String> {
        self.voice_made(voice)?
            .iter()
            .find(|m| m.id == id)
            .cloned()
            .ok_or_else(|| format!("no made line {id} of {voice}"))
    }

    /// The sound of a made line.
    pub(crate) fn made_clip(&mut self, voice: &str, id: u64) -> Result<super::audition::Clip, String> {
        let made = self.made_of(voice, id)?;
        let bytes = std::fs::read(&made.file).map_err(|e| format!("{}: {e}", made.file.display()))?;
        let pcm = crate::voice::audio::read_wav(&bytes).map_err(|e| e.to_string())?;
        Ok(super::audition::Clip { rate: pcm.rate, channels: 1, pcm: pcm.samples.into() })
    }

    /// Takes a made line off the list, with its file. The copy a package
    /// has stays.
    pub fn made_remove(&mut self, voice: &str, id: u64) -> Result<(), String> {
        let made = self.made_of(voice, id)?;
        self.change_made(voice, |lines| lines.retain(|m| m.id != id))?;
        match std::fs::remove_file(&made.file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", made.file.display())),
            _ => Ok(()),
        }
    }

    /// Puts a made line back as a draft with its take, to hear, keep or say
    /// again. The draft's id.
    pub fn made_open(&mut self, voice: &str, id: u64) -> Result<u64, VoiceError> {
        let made = self.made_of(voice, id).map_err(VoiceError::Invalid)?;
        let draft = self.new_line_start(made.beside.as_deref(), Some(voice), "", &made.text)?;
        self.new_line_take_back(draft, &made)?;
        Ok(draft)
    }
}
