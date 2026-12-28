//! Who the voices are: the characters the game has
//! ([`crate::voice::dataset::CHARACTERS`]), what the user changed about one
//! (its name, how its lines end, where else they are, the language they are
//! heard in), and the user's own voices. A change is `voice.json` in the
//! voice's folder. docs/apps/studio/design/voice.md, "This voice".

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::App;
use super::voices::ANNOUNCER;
use crate::voice::dataset::{self, Rules};
use crate::voice::{VoiceError, write_atomic};

/// The file, in the voice's folder.
pub const CAST: &str = "voice.json";

/// The languages a voice's lines are heard in: the code whisper.cpp takes,
/// and the word for it.
pub const LANGUAGES: [(&str, &str); 9] = [
    ("en", "English"),
    ("fr", "French"),
    ("de", "German"),
    ("it", "Italian"),
    ("es", "Spanish"),
    ("pt", "Portuguese"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("zh", "Chinese"),
];

/// What the user set about a voice.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cast {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// How its lines end: the letters after the last `_` of a sound's name
    /// (`cor`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends: Option<Vec<String>>,
    /// Folders its lines are in besides: pieces of a tag path.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The user made this voice; it is none of the game's.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
}

/// What `voice.cast.set` changes: a field left out stays.
#[derive(Clone, Debug, Default)]
pub struct CastChange {
    pub name: Option<String>,
    pub ends: Option<Vec<String>>,
    pub folders: Option<Vec<String>>,
    pub language: Option<String>,
}

/// How a voice is spoken of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pronouns {
    /// She, he or they.
    pub they: &'static str,
    /// Her, his or their.
    pub their: &'static str,
    /// Her, him or them.
    pub them: &'static str,
    pub says: &'static str,
}

const SHE: Pronouns = Pronouns { they: "she", their: "her", them: "her", says: "says" };
const HE: Pronouns = Pronouns { they: "he", their: "his", them: "him", says: "says" };
const THEY: Pronouns = Pronouns { they: "they", their: "their", them: "them", says: "say" };

/// How `voice` is spoken of. A voice of the user's own is they.
pub fn pronouns(voice: &str) -> Pronouns {
    match voice {
        "cortana" | "miranda" => SHE,
        "gravemind" => Pronouns { they: "it", their: "its", them: "it", says: "says" },
        ANNOUNCER => HE,
        v if dataset::character(v).is_some() => HE,
        _ => THEY,
    }
}

fn check_ends(ends: &[String]) -> Result<Vec<String>, VoiceError> {
    let mut out = Vec::new();
    for e in ends {
        let code = e.trim().trim_start_matches('_').to_ascii_lowercase();
        if code.is_empty() {
            continue;
        }
        if !(2..=4).contains(&code.len()) || !code.chars().all(|c| c.is_ascii_lowercase()) {
            return Err(VoiceError::Invalid(format!("ends: {e:?} is not two to four letters, as in _cor")));
        }
        if !out.contains(&code) {
            out.push(code);
        }
    }
    Ok(out)
}

/// Names alone, for the command worker. Do not read datasets or load a
/// voice model just to find a document.
pub(super) fn command_names(root: &std::path::Path) -> Vec<(String, String)> {
    let mut names: std::collections::BTreeMap<_, _> = dataset::CHARACTERS.iter()
        .map(|c| (c.id.to_owned(), c.name.to_owned())).collect();
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else { continue };
        if dataset::check_id(&id).is_err() { continue; }
        if let Ok(cast) = read_cast(&entry.path().join(CAST))
            && (cast.own || names.contains_key(&id))
        {
            if let Some(name) = cast.name {
                names.insert(id, name);
            } else {
                names.entry(id.clone()).or_insert(id);
            }
        }
    }
    names.insert(ANNOUNCER.into(), "Announcer".into());
    names.into_iter().collect()
}

fn read_cast(file: &std::path::Path) -> Result<Cast, VoiceError> {
    match std::fs::read(file) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| VoiceError::Io(format!("{}: {e}", file.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Cast::default()),
        Err(e) => Err(VoiceError::Io(format!("{}: {e}", file.display()))),
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    fn cast_file(&self, voice: &str) -> PathBuf {
        self.voices_dir().join(voice).join(CAST)
    }

    /// What the user set about `voice`, or why its file does not read.
    pub fn voice_cast(&self, voice: &str) -> Result<Cast, VoiceError> {
        read_cast(&self.cast_file(voice))
    }

    /// The user's own voices, in order of id.
    pub fn own_voices(&self) -> Vec<String> {
        let mut own: Vec<String> = std::fs::read_dir(self.voices_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_owned))
            .filter(|id| dataset::character(id).is_none() && dataset::check_id(id).is_ok())
            .filter(|id| self.voice_cast(id).is_ok_and(|c| c.own))
            .collect();
        own.sort();
        own
    }

    /// The name of `voice`; `None` for what is no voice.
    pub fn voice_name(&self, voice: &str) -> Option<String> {
        dataset::check_id(voice).ok()?;
        let cast = self.voice_cast(voice).unwrap_or_default();
        let table = dataset::character(voice).map(|c| c.name);
        match (cast.name, table) {
            (Some(n), Some(_)) => Some(n),
            (None, Some(n)) => Some(n.to_owned()),
            (n, None) => cast.own.then(|| n.unwrap_or_else(|| voice.to_owned())),
        }
    }

    /// Which sounds are `voice`'s.
    pub fn voice_rules(&self, voice: &str, paths: Option<&[String]>) -> Result<Rules, VoiceError> {
        dataset::check_id(voice)?;
        if let Some(p) = paths.filter(|p| !p.is_empty()) {
            return Ok(Rules::paths(p));
        }
        let cast = self.voice_cast(voice)?;
        let mut rules = match dataset::character(voice) {
            Some(c) => Rules::of(c),
            None if cast.own => Rules::default(),
            None => {
                return Err(VoiceError::Invalid(format!(
                    "character: {voice:?} is not one ick knows ({}); pass paths to name its tags",
                    dataset::CHARACTERS.iter().map(|c| c.id).collect::<Vec<_>>().join(", ")
                )));
            }
        };
        if let Some(ends) = cast.ends {
            rules.codes = ends;
        }
        rules.contains.extend(Rules::paths(&cast.folders).contains);
        Ok(rules)
    }

    /// The language `voice`'s lines are heard in.
    pub fn voice_language(&self, voice: &str) -> String {
        self.voice_cast(voice).ok().and_then(|c| c.language).unwrap_or_else(|| "en".to_owned())
    }

    /// Changes what is set about `voice`. An empty name, list or language
    /// is the game's own again.
    pub fn voice_cast_set(&mut self, voice: &str, change: CastChange) -> Result<Cast, VoiceError> {
        if self.voice_name(voice).is_none() {
            return Err(VoiceError::Invalid(format!("{voice:?} is no voice: voice.newline.voices lists them")));
        }
        let mut cast = self.voice_cast(voice)?;
        if let Some(n) = change.name {
            cast.name = Some(n.trim().to_owned()).filter(|n| !n.is_empty());
        }
        if let Some(e) = change.ends {
            cast.ends = Some(check_ends(&e)?).filter(|e| !e.is_empty());
        }
        if let Some(f) = change.folders {
            cast.folders = f.iter().map(|p| dataset::norm(p)).filter(|p| !p.is_empty()).collect();
        }
        if let Some(l) = change.language {
            let l = l.trim().to_ascii_lowercase();
            if !l.is_empty() && !LANGUAGES.iter().any(|(code, _)| *code == l) {
                return Err(VoiceError::Invalid(format!(
                    "language: one of {}, not {l:?}",
                    LANGUAGES.map(|(code, _)| code).join(", ")
                )));
            }
            cast.language = Some(l).filter(|l| !l.is_empty());
        }
        self.write_cast(voice, &cast)?;
        Ok(cast)
    }

    fn write_cast(&mut self, voice: &str, cast: &Cast) -> Result<(), VoiceError> {
        let text = serde_json::to_string_pretty(cast).map_err(|e| VoiceError::Io(e.to_string()))? + "\n";
        write_atomic(&self.cast_file(voice), text.as_bytes())?;
        self.voices_changed();
        Ok(())
    }

    /// Makes a voice of the user's own. Its id is made of its name.
    pub fn voice_cast_add(&mut self, name: &str) -> Result<String, VoiceError> {
        let name = name.trim();
        let mut id = super::new_line::slug(name);
        if id.is_empty() {
            return Err(VoiceError::Invalid("name: a name with letters in it".into()));
        }
        let stem = id.clone();
        let mut n = 2;
        while dataset::character(&id).is_some() || self.voices_dir().join(&id).exists() {
            id = format!("{stem}_{n}");
            n += 1;
        }
        self.write_cast(&id, &Cast { name: Some(name.to_owned()), own: true, ..Cast::default() })?;
        Ok(id)
    }

    /// Takes a voice of the user's own off the list. What it read, learnt
    /// and made stays in its folder, which is the answer. Not while a step
    /// of its set-up runs: that writes in the folder.
    pub fn voice_cast_remove(&mut self, voice: &str) -> Result<PathBuf, VoiceError> {
        if !self.own_voices().iter().any(|v| v == voice) {
            return Err(VoiceError::Invalid(format!("{voice:?} is not a voice of your own: the game's stay")));
        }
        if self.voices.running_job().is_some_and(|(of, _)| of.as_deref() == Some(voice)) {
            return Err(VoiceError::Busy("a step of its set-up is running: stop it first".into()));
        }
        let file = self.cast_file(voice);
        std::fs::remove_file(&file).map_err(|e| VoiceError::Io(format!("{}: {e}", file.display())))?;
        let dir = self.voices_dir().join(voice);
        // A folder with nothing else in it goes with it: its name is free.
        if std::fs::read_dir(&dir).is_ok_and(|mut left| left.next().is_none()) {
            let _ = std::fs::remove_dir(&dir);
        }
        if self.voices.doc.as_deref() == Some(voice) {
            self.voices.doc = None;
        }
        self.voices_changed();
        Ok(dir)
    }

    /// What is set about `voice`, with what holds when nothing is.
    pub fn voice_cast_json(&self, voice: &str) -> Result<Value, VoiceError> {
        let cast = self.voice_cast(voice)?;
        let rules = self.voice_rules(voice, None)?;
        Ok(json!({
            "voice": voice,
            "name": self.voice_name(voice),
            "ends": rules.codes,
            "folders": cast.folders,
            "language": self.voice_language(voice),
            "own": cast.own,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_a_voices_lines_end_is_two_to_four_letters() {
        let of = |v: &[&str]| check_ends(&v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        assert_eq!(of(&["_cor", "COR", " mc "]).unwrap(), ["cor", "mc"]);
        assert!(of(&["cortana"]).is_err());
        assert!(of(&["c1"]).is_err());
        assert!(of(&[""]).unwrap().is_empty());
    }

    #[test]
    fn a_voice_is_spoken_of_as_who_it_is() {
        assert_eq!(pronouns("cortana").their, "her");
        assert_eq!(pronouns("johnson").they, "he");
        assert_eq!(pronouns("lake_guide").they, "they");
    }
}
