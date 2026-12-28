//! The lines of a voice as the Voice screen lists them: the real ones of
//! the shown level (their sounds found by the voice's rules, their words
//! from the level's subtitles or from what this Mac heard), the lines the
//! voice made ([`super::voice_made`]) and the drafts that wait to be said.
//! docs/apps/studio/design/voice.md, "The lines"; `voice.lines`.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};

use super::App;
use super::audition::Clip;
use super::voices::{ENVELOPE, envelope};
use crate::voice::audio;
use crate::voice::dataset::{self, DialogueSound, TextFrom};

/// The silence between a real line and a take heard after it.
const GAP_MS: usize = 350;

/// Where a real line's words are from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordsFrom {
    Subtitle,
    /// Written down by this Mac.
    Heard,
    /// Nobody has listened yet.
    NotYet,
    /// This Mac listened, and heard no words.
    Nothing,
}

impl WordsFrom {
    pub fn id(self) -> &'static str {
        match self {
            WordsFrom::Subtitle => "subtitle",
            WordsFrom::Heard => "heard",
            WordsFrom::NotYet => "not yet",
            WordsFrom::Nothing => "nothing",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            WordsFrom::Subtitle => "Subtitle",
            WordsFrom::Heard => "Written down here",
            WordsFrom::NotYet => "",
            WordsFrom::Nothing => "Nothing to hear",
        }
    }
}

/// A real line of the shown level.
#[derive(Clone, Debug)]
pub struct RealLine {
    pub tag: String,
    pub sound: DialogueSound,
    /// How long it is, once it was read.
    pub ms: Option<u64>,
    /// Its loudness in [`ENVELOPE`] bars; empty until it was read.
    pub envelope: Vec<u8>,
    pub words: Option<String>,
    pub from: WordsFrom,
    /// Why it does not read.
    pub why: Option<String>,
}

/// The spoken sounds of the shown level.
#[derive(Default)]
pub struct Level {
    /// The level that was read.
    map: Option<String>,
    why: Option<String>,
    sounds: Vec<DialogueSound>,
    subtitles: HashMap<String, String>,
    /// How many of them each voice has.
    counts: BTreeMap<String, usize>,
    lines: HashMap<String, Vec<RealLine>>,
}

impl Level {
    pub fn map(&self) -> Option<&str> {
        self.map.as_deref()
    }

    /// Why the level's sounds do not read.
    pub fn why(&self) -> Option<&str> {
        self.why.as_deref()
    }

    pub fn count(&self, voice: &str) -> usize {
        self.counts.get(voice).copied().unwrap_or(0)
    }

    /// Forgets whose line is whose: the rules or the words changed. What
    /// was read of the sounds stays with them.
    pub(super) fn sort_again(&mut self) {
        self.counts.clear();
        self.lines.clear();
    }
}

/// Which lines are listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shown {
    #[default]
    All,
    Real,
    Made,
    ToSay,
    NoWords,
}

impl Shown {
    pub const ALL: [Shown; 5] = [Shown::All, Shown::Real, Shown::Made, Shown::ToSay, Shown::NoWords];

    pub fn id(self) -> &'static str {
        match self {
            Shown::All => "all",
            Shown::Real => "real",
            Shown::Made => "made",
            Shown::ToSay => "to say",
            Shown::NoWords => "no words",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Shown::All => "Every line",
            Shown::Real => "Real lines",
            Shown::Made => "Made lines",
            Shown::ToSay => "Lines to say",
            Shown::NoWords => "Not written down yet",
        }
    }

    pub fn parse(s: &str) -> Option<Shown> {
        Shown::ALL.into_iter().find(|v| v.id() == s)
    }
}

/// A row of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Real(String),
    Made(u64),
    Draft(u64),
}

/// What the Voice screen shows of a voice. The window and `voice.view` set
/// the same one.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub shown: Shown,
    /// The words looked for in the lines.
    pub find: String,
    pub picked: Option<Pick>,
    /// Every row is listed, not only the first.
    pub all: bool,
}

/// The rows that are listed before "Show all".
pub const FIRST_ROWS: usize = 40;

/// A row as it is listed.
#[derive(Clone, Debug)]
pub struct Row {
    pub pick: Pick,
    pub name: String,
    pub words: Option<String>,
    /// Where the words are from, or what the made line is.
    pub from: String,
    pub ms: Option<u64>,
    pub envelope: Vec<u8>,
    /// Why it does not play.
    pub why: Option<String>,
}

impl Row {
    fn holds(&self, find: &str) -> bool {
        let find = find.trim().to_lowercase();
        find.is_empty()
            || self.name.to_lowercase().contains(&find)
            || self.words.as_ref().is_some_and(|w| w.to_lowercase().contains(&find))
    }

    /// What it is, for a caller: `real`, `made` or `draft`.
    pub fn kind(&self) -> &'static str {
        match self.pick {
            Pick::Real(_) => "real",
            Pick::Made(_) => "made",
            Pick::Draft(_) => "draft",
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The level the lines are of: the one the screens show.
    fn voice_map(&mut self) -> Option<String> {
        // The tests' invented levels are shown by no screen: the first is.
        if self.voices.lines.is_some() {
            return self.with_lines(|src| src.maps().into_iter().next());
        }
        self.shown_map_name().map(str::to_owned)
    }

    /// Reads the shown level's spoken sounds, when it is another level than
    /// before, and counts whose they are.
    pub fn voice_level(&mut self) -> &Level {
        let map = self.voice_map();
        if self.voices.level.map != map {
            self.voices.level = Level { map: map.clone(), ..Level::default() };
            if let Some(name) = &map {
                let read = self.with_lines(|src| Ok::<_, String>((src.dialogue(name)?, src.subtitles(name)?)));
                match read {
                    Ok((sounds, subtitles)) => {
                        self.voices.level.sounds = sounds;
                        self.voices.level.subtitles = subtitles
                            .into_iter()
                            .filter_map(|(k, v)| Some((k.to_ascii_lowercase(), dataset::clean_text(&v)?)))
                            .collect();
                    }
                    Err(why) => self.voices.level.why = Some(why),
                }
            }
        }
        if self.voices.level.counts.is_empty() {
            let ids = self.voice_ids();
            let rules: Vec<_> = ids.into_iter().filter_map(|id| Some((self.voice_rules(&id, None).ok()?, id))).collect();
            let level = &mut self.voices.level;
            level.counts = rules
                .into_iter()
                .map(|(r, id)| (id, level.sounds.iter().filter(|s| r.matches(&s.name)).count()))
                .collect();
        }
        &self.voices.level
    }

    /// `voice`'s real lines on the shown level.
    pub fn voice_real_lines(&mut self, voice: &str) -> &[RealLine] {
        self.voice_level();
        if !self.voices.level.lines.contains_key(voice) {
            let manifest = self.voices_dir().join(voice).join(dataset::MANIFEST);
            let heard: HashMap<String, (Option<String>, TextFrom)> = dataset::read_manifest(&manifest)
                .unwrap_or_default()
                .into_iter()
                .filter(|l| l.permutation == 0)
                .map(|l| (dataset::norm(&l.source_tag), (l.text, l.text_from)))
                .collect();
            let rules = self.voice_rules(voice, None).ok();
            let level = &mut self.voices.level;
            let lines = level
                .sounds
                .iter()
                .filter(|s| rules.as_ref().is_some_and(|r| r.matches(&s.name)))
                .map(|s| {
                    let norm = dataset::norm(&s.name);
                    let (words, from) = match (heard.get(&norm), level.subtitles.get(dataset::leaf(&norm))) {
                        (Some((Some(t), TextFrom::Asr)), _) => (Some(t.clone()), WordsFrom::Heard),
                        (Some((Some(t), _)), _) => (Some(t.clone()), WordsFrom::Subtitle),
                        (Some((None, TextFrom::None)), _) => (None, WordsFrom::Nothing),
                        (_, Some(t)) => (Some(t.clone()), WordsFrom::Subtitle),
                        _ => (None, WordsFrom::NotYet),
                    };
                    RealLine { tag: s.name.clone(), sound: s.clone(), ms: None, envelope: Vec::new(), words, from, why: None }
                })
                .collect();
            level.lines.insert(voice.to_owned(), lines);
        }
        &self.voices.level.lines[voice]
    }

    /// Reads up to `most` of `voice`'s real lines that were not read yet:
    /// how long each is, and its waveform. True while some are left.
    pub fn voice_measure(&mut self, voice: &str, most: usize) -> bool {
        let Some(map) = self.voice_level().map.clone() else { return false };
        let unread: Vec<(usize, DialogueSound)> = self
            .voice_real_lines(voice)
            .iter()
            .enumerate()
            .filter(|(_, l)| l.ms.is_none() && l.why.is_none())
            .take(most + 1)
            .map(|(i, l)| (i, l.sound.clone()))
            .collect();
        let left = unread.len() > most;
        let read: Vec<_> = if unread.is_empty() {
            Vec::new()
        } else {
            self.with_lines(|src| {
                unread.iter().take(most).map(|(i, s)| (*i, src.permutations(&map, s), src.decode(&map, s, 0))).collect()
            })
        };
        let Some(lines) = self.voices.level.lines.get_mut(voice) else { return false };
        for (i, ways, sound) in read {
            let l = &mut lines[i];
            match sound {
                Ok(d) => {
                    let frames = d.pcm.len() / usize::from(d.channels.max(1));
                    l.ms = Some(frames as u64 * 1000 / u64::from(d.rate.max(1)));
                    l.envelope = envelope(&dataset::downmix(&d.pcm, d.channels), ENVELOPE);
                }
                Err(why) => l.why = Some(why),
            }
            // A subtitle names the sound, not one of the ways it is said.
            if ways.is_ok_and(|n| n > 1) && l.from == WordsFrom::Subtitle {
                (l.words, l.from) = (None, WordsFrom::NotYet);
            }
        }
        left
    }

    /// The rows of `voice`: what waits to be said, what it made (newest
    /// first), then its real lines. All of them: [`FIRST_ROWS`] is the
    /// screen's.
    pub fn voice_rows(&mut self, voice: &str, shown: Shown, find: &str) -> Result<Vec<Row>, String> {
        let mut rows = Vec::new();
        if matches!(shown, Shown::All | Shown::ToSay) {
            let nl = &self.voices.new_lines;
            rows.extend(
                nl.drafts
                    .iter()
                    .filter(|d| d.character.as_deref() == Some(voice) && !d.text.trim().is_empty())
                    .filter(|d| nl.open != Some(d.id) && !d.takes.iter().any(|t| t.said.is_some()))
                    .map(|d| Row {
                        pick: Pick::Draft(d.id),
                        name: dataset::leaf(&d.tag()).to_owned(),
                        words: Some(d.text.clone()),
                        from: if d.busy() { "Being said" } else { "To say" }.to_owned(),
                        ms: None,
                        envelope: Vec::new(),
                        why: d.takes.iter().find_map(|t| t.state.why()).map(str::to_owned),
                    }),
            );
        }
        if matches!(shown, Shown::All | Shown::Made) {
            rows.extend(self.voice_made(voice)?.iter().rev().map(|m| Row {
                pick: Pick::Made(m.id),
                name: m.kept.as_ref().map_or_else(|| super::new_line::slug(&m.text), |k| dataset::leaf(&k.tag).to_owned()),
                words: Some(m.text.clone()),
                from: match &m.kept {
                    Some(k) => format!("Made, kept in {}", k.package),
                    None => "Made".to_owned(),
                },
                ms: Some(m.duration_ms),
                envelope: m.envelope.clone(),
                why: None,
            }));
        }
        if matches!(shown, Shown::All | Shown::Real | Shown::NoWords) {
            rows.extend(
                self.voice_real_lines(voice)
                    .iter()
                    .filter(|l| shown != Shown::NoWords || l.words.is_none())
                    .map(|l| Row {
                        pick: Pick::Real(l.tag.clone()),
                        name: dataset::leaf(&l.tag).to_owned(),
                        words: l.words.clone(),
                        from: l.from.words().to_owned(),
                        ms: l.ms,
                        envelope: l.envelope.clone(),
                        why: l.why.clone(),
                    }),
            );
        }
        rows.retain(|r| r.holds(find));
        Ok(rows)
    }

    /// The sound of `voice`'s real line `tag`, on the shown level.
    fn real_clip(&mut self, voice: &str, tag: &str) -> Result<Clip, String> {
        let wanted = dataset::norm(tag);
        let sound = self
            .voice_real_lines(voice)
            .iter()
            .find(|l| dataset::norm(&l.tag) == wanted)
            .map(|l| l.sound.clone())
            .ok_or_else(|| format!("{tag} is no line of {voice} on this level"))?;
        let map = self.voices.level.map.clone().unwrap_or_default();
        let d = self.with_lines(|src| src.decode(&map, &sound, 0))?;
        Ok(Clip { rate: d.rate, channels: d.channels, pcm: d.pcm.into() })
    }

    /// Plays a line of `voice`: a real one, or one it made.
    pub fn voice_play(&mut self, voice: &str, pick: &Pick) -> Result<(), String> {
        let clip = match pick {
            Pick::Real(tag) => self.real_clip(voice, tag)?,
            Pick::Made(id) => self.made_clip(voice, *id)?,
            Pick::Draft(id) => {
                let n = self.voices.new_lines.draft(*id).and_then(|d| d.front()).map(|t| t.n);
                return self.new_line_play(*id, n.ok_or("the line has not been said yet")?);
            }
        };
        self.sound_play_clip(&clip).map(drop).map_err(|e| e.to_string())
    }

    /// Plays a real line and then take `n` of `draft`, to hear one beside
    /// the other. The real line is `real`, else the one the take copied,
    /// else the voice's first on this level. Its tag is the answer.
    pub fn voice_compare(&mut self, draft: u64, n: usize, real: Option<&str>) -> Result<String, String> {
        let (voice, said, like) = {
            let d = self.voices.new_lines.draft(draft).ok_or_else(|| format!("no new line {draft}"))?;
            let t = d.take(n).ok_or_else(|| format!("take {n} is not made yet"))?;
            let said = t.said.clone().ok_or_else(|| format!("take {n} has not been said"))?;
            (d.character.clone().unwrap_or_default(), said, d.how.like.clone())
        };
        let lines = self.voice_real_lines(&voice);
        let on_level = |t: &str| lines.iter().any(|l| dataset::norm(&l.tag) == dataset::norm(t));
        let tag = match (real, like) {
            (Some(t), _) => t.to_owned(),
            (None, Some(t)) if on_level(&t) => t,
            _ => lines
                .first()
                .map(|l| l.tag.clone())
                .ok_or("There is no real line of this voice on this level to hear beside it")?,
        };
        let real = self.real_clip(&voice, &tag)?;
        let mut pcm = dataset::resample(&dataset::downmix(&real.pcm, real.channels), real.rate, audio::RATE);
        pcm.extend(std::iter::repeat_n(0, audio::RATE as usize * GAP_MS / 1000));
        pcm.extend(dataset::resample(&said.pcm, said.levels.rate, audio::RATE));
        let clip = Clip { rate: audio::RATE, channels: 1, pcm: pcm.into() };
        self.sound_play_clip(&clip).map_err(|e| e.to_string())?;
        Ok(tag)
    }

    /// A row, as `voice.lines` gives it.
    pub fn voice_row_json(r: &Row) -> Value {
        let id = match &r.pick {
            Pick::Real(tag) => json!(tag),
            Pick::Made(id) | Pick::Draft(id) => json!(id),
        };
        json!({
            "kind": r.kind(),
            "id": id,
            "name": r.name,
            "words": r.words,
            "from": r.from,
            "duration_ms": r.ms,
            "why": r.why,
        })
    }
}
