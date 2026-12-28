//! How the voices stand, and the four steps that make one ready: find its
//! lines, write down what it says, teach the voice, say something new
//! ([`Card`]). The window's Set up and `voice.state` show the same cards.
//! docs/apps/studio/design/voice.md, "Set up".

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use host_shell::words;
use serde_json::{Value, json};

use super::App;
use super::voice_cast::{Pronouns, pronouns};
use super::voice_takes::engine_of;
use super::voices::{ANNOUNCER, BuildParams, Heard, JobView, VoiceStatus, share_of};
use crate::voice::dataset::{self, CHARACTERS, Options, Summary};
use crate::voice::maker::Standing;
use crate::voice::{VoiceError, readable};

/// How long what was looked at holds. The announcer's key is asked of the
/// Keychain, which is slower.
const HOLDS: Duration = Duration::from_secs(3);
const KEY_HOLDS: Duration = Duration::from_secs(60);

/// What is known of a voice.
#[derive(Clone, Debug)]
pub struct Facts {
    pub status: VoiceStatus,
    pub standing: Standing,
    /// Its lines, when they were read.
    pub summary: Option<Summary>,
    /// How long all its lines are, with words or without.
    pub all_ms: u64,
    /// The levels they were read from.
    pub maps_read: usize,
}

impl Facts {
    /// What its lines take on this Mac: 24 kHz, 16 bits, one channel.
    pub fn bytes(&self) -> u64 {
        let clips = self.summary.as_ref().map_or(0, |s| s.lines as u64);
        self.all_ms * u64::from(dataset::RATE) * 2 / 1000 + clips * 44
    }
}

/// A voice in the list of voices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub own: bool,
}

/// What was looked at, and when.
#[derive(Default)]
pub struct FactsKept {
    of: HashMap<String, (Instant, Arc<Facts>)>,
    people: Option<(Instant, Arc<[Person]>)>,
    /// A job ran when they were last looked at.
    busy: bool,
}

/// How a step stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Done,
    Running,
    /// Not done yet.
    Waiting,
    /// It cannot be done, or it failed.
    Warning,
}

impl Mark {
    pub fn id(self) -> &'static str {
        match self {
            Mark::Done => "done",
            Mark::Running => "running",
            Mark::Waiting => "waiting",
            Mark::Warning => "warning",
        }
    }
}

/// What a step's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    ReadLevel,
    ReadAll,
    Listen,
    Teach,
    Write,
    Announcer,
    LookAgain,
}

impl Act {
    pub const ALL: [Act; 7] =
        [Act::ReadLevel, Act::ReadAll, Act::Listen, Act::Teach, Act::Write, Act::Announcer, Act::LookAgain];

    pub fn id(self) -> &'static str {
        match self {
            Act::ReadLevel => "read-level",
            Act::ReadAll => "read-all",
            Act::Listen => "listen",
            Act::Teach => "teach",
            Act::Write => "write",
            Act::Announcer => "announcer",
            Act::LookAgain => "look-again",
        }
    }

    /// The call that does the same.
    pub fn call(self) -> &'static str {
        match self {
            Act::ReadLevel | Act::ReadAll => "voice.read",
            Act::Listen => "voice.listen",
            Act::Teach => "voice.teach.start",
            Act::Write | Act::Announcer => "voice.view",
            Act::LookAgain => "voice.state",
        }
    }
}

/// A step's button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub act: Act,
    pub words: String,
    pub does: String,
    /// Why it is off.
    pub off: Option<String>,
}

/// One step.
#[derive(Clone, Debug)]
pub struct Card {
    pub id: &'static str,
    pub title: String,
    pub mark: Mark,
    pub words: String,
    /// How far it is, 0 to 1, while it runs.
    pub progress: Option<f32>,
    /// `41 of 90`.
    pub count: Option<String>,
    /// The line it is at.
    pub clip: Option<Heard>,
    /// `About 2 minutes left`.
    pub left: Option<String>,
    pub buttons: Vec<Button>,
}

/// The steps of a voice.
#[derive(Clone, Debug)]
pub struct SetUp {
    pub voice: String,
    pub cards: Vec<Card>,
    /// What stays on this Mac.
    pub note: String,
}

impl SetUp {
    /// The step that runs.
    pub fn running(&self) -> Option<&Card> {
        self.cards.iter().find(|c| c.mark == Mark::Running)
    }
}

/// `5 minutes 48 seconds`.
pub fn long(ms: u64) -> String {
    let s = (ms + 500) / 1000;
    let of = |n: u64, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    match (s / 60, s % 60) {
        (0, s) => of(s, "second"),
        (m, 0) => of(m, "minute"),
        (m, s) => format!("{} {}", of(m, "minute"), of(s, "second")),
    }
}

/// How much longer a job takes that did `done` things in `took` and has
/// `left` to do; `None` before that can be told.
pub fn time_left(took: Duration, done: u64, left: u64) -> Option<String> {
    if done == 0 || took < Duration::from_secs(3) {
        return None;
    }
    let s = took.as_secs_f64() / done as f64 * left as f64;
    Some(match (s / 60.0).round() as u64 {
        0 => "Less than a minute left".to_owned(),
        1 => "About a minute left".to_owned(),
        m if m < 90 => format!("About {m} minutes left"),
        m => format!("About {} hours left", (m as f64 / 60.0).round() as u64),
    })
}

/// How far a job is, where it counts.
pub fn share_of_job(job: &JobView) -> Option<f32> {
    (job.progress.total > 0).then(|| share_of(&job.progress))
}

pub(super) fn left_of(job: &JobView) -> Option<String> {
    let (at, first) = job.feed.first?;
    let p = &job.progress;
    time_left(at.elapsed(), p.done.saturating_sub(first), p.total.saturating_sub(p.done))
}

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// The jobs of a voice as its steps see them.
struct Jobs {
    /// The job that runs, whosever it is.
    now: Option<JobView>,
    /// The one that runs is this voice's.
    mine: bool,
    /// Why the voice's last job failed, by kind.
    failed: HashMap<&'static str, String>,
}

impl Jobs {
    fn running(&self, kind: &str) -> Option<&JobView> {
        self.now.as_ref().filter(|j| self.mine && j.kind == kind)
    }

    fn off(&self) -> Option<String> {
        self.now.as_ref().map(|_| "Something else is running. It can start when that is done, or is stopped".to_owned())
    }
}

fn find(f: &Facts, of: &Pronouns, here: usize, level: bool, jobs: &Jobs) -> Card {
    let shut = |act: Act, off: Option<String>| match act {
        Act::ReadLevel => Button {
            act,
            words: "Read this level".into(),
            does: format!("Find {} lines on the level that is open", of.their),
            off: off.or_else(|| (!level).then(|| "Open a level first".into())),
        },
        _ => Button {
            act,
            words: "Read every level".into(),
            does: format!("Find {} lines on every level there is", of.their),
            off,
        },
    };
    let mut card = Card {
        id: "find",
        title: format!("Find {} lines", of.their),
        mark: Mark::Waiting,
        words: String::new(),
        progress: None,
        count: None,
        clip: None,
        left: None,
        buttons: vec![shut(Act::ReadLevel, jobs.off()), shut(Act::ReadAll, jobs.off())],
    };
    if let Some(j) = jobs.running("dataset") {
        let p = &j.progress;
        card.mark = Mark::Running;
        card.progress = Some(share_of(p));
        card.count = (p.total > 0).then(|| format!("{} of {}", p.done, p.total));
        card.words = format!(
            "{} of {} read. {} found.",
            p.done,
            count(p.total as usize, "level"),
            count(j.feed.found as usize, "line"),
        );
        card.left = left_of(j);
        card.buttons.clear();
    } else if let Some(s) = &f.summary {
        card.mark = Mark::Done;
        card.words = format!(
            "{} from {}, {}. Radio lines and shouts are left out.",
            count(s.lines, "line"),
            count(f.maps_read, "level"),
            long(f.all_ms),
        );
        if s.lines == 0 {
            card.mark = Mark::Warning;
            card.words = format!("No line of this voice was clear enough to learn from. Read every level, or see how {} lines end.", of.their);
        }
    } else if let Some(why) = jobs.failed.get("dataset") {
        card.mark = Mark::Warning;
        card.words = why.clone();
    } else {
        card.words = match (level, here) {
            (false, _) => "No level is open.".into(),
            (true, 0) => format!("{} {} nothing on this level.", cap(of.they), of.says),
            (true, n) => format!("{} on this level.", count(n, "line")),
        };
    }
    card
}

fn write_down(f: &Facts, of: &Pronouns, jobs: &Jobs) -> Card {
    let here = words::this_computer();
    let mut card = Card {
        id: "listen",
        title: format!("Write down what {} {}", of.they, of.says),
        mark: Mark::Waiting,
        words: String::new(),
        progress: None,
        count: None,
        clip: None,
        left: None,
        buttons: Vec::new(),
    };
    let Some(s) = &f.summary else {
        card.words = format!("Find {} lines first.", of.their);
        return card;
    };
    let subtitles = match s.from_subtitle {
        0 => String::new(),
        1 => " One other has a subtitle.".into(),
        n => format!(" The other {n} have subtitles."),
    };
    if let Some(j) = jobs.running("transcribe") {
        let p = &j.progress;
        card.mark = Mark::Running;
        if p.stage == "transcribe" {
            card.progress = Some(share_of(p));
            card.count = Some(format!("{} of {}", p.done, p.total));
            card.words = format!("{} of {}.{subtitles} It runs on {here}.", p.done, p.total);
            card.clip = j.feed.clips.back().cloned();
            card.left = left_of(j);
        } else {
            card.words = words::fixed("Getting ready to listen. The first time, that fetches what this Mac listens with.").into();
        }
        return card;
    }
    if s.pending_asr > 0 {
        card.words = match jobs.failed.get("transcribe") {
            Some(why) => {
                card.mark = Mark::Warning;
                why.clone()
            }
            None => format!("{} have no words yet.{subtitles} It runs on {here}.", count(s.pending_asr, "line")),
        };
        card.buttons.push(Button {
            act: Act::Listen,
            words: "Write them down".into(),
            does: format!("Listen to {} lines on {here}, and write down the words", of.their),
            off: jobs.off(),
        });
        return card;
    }
    if s.lines == 0 {
        card.words = "There are no lines to listen to.".into();
        return card;
    }
    card.mark = Mark::Done;
    let mut parts = Vec::new();
    if s.from_subtitle > 0 {
        parts.push(format!("{} from subtitles", s.from_subtitle));
    }
    if s.from_asr > 0 {
        parts.push(format!("{} written down here", s.from_asr));
    }
    if s.no_text > 0 {
        parts.push(format!("{} with nothing to hear", s.no_text));
    }
    card.words = format!("{}: {}.", count(s.lines, "line"), parts.join(", "));
    card
}

fn teach(f: &Facts, of: &Pronouns, jobs: &Jobs) -> Card {
    let here = words::this_computer();
    let with_words = f.summary.as_ref().map_or(0, |s| s.usable_ms);
    let needs = (f.standing.needs_minutes * 60_000.0) as u64;
    let mut card = Card {
        id: "teach",
        title: "Teach the voice".into(),
        mark: Mark::Waiting,
        words: String::new(),
        progress: None,
        count: None,
        clip: None,
        left: None,
        buttons: Vec::new(),
    };
    if let Some(j) = jobs.running("train") {
        let p = &j.progress;
        card.mark = Mark::Running;
        card.progress = Some(share_of(p));
        card.count = (p.total > 0).then(|| format!("{} of {}", p.done, p.total));
        card.words = match &card.count {
            Some(c) => format!("Step {c}. It runs on {here}."),
            None => format!("Getting ready. It runs on {here}."),
        };
        card.left = left_of(j);
        return card;
    }
    let short = (with_words < needs).then(|| {
        let has = if with_words == 0 { "none".to_owned() } else { long(with_words) };
        let how = match &f.summary {
            Some(s) if s.pending_asr > 0 => format!(", so write down what {} {} first", of.they, of.says),
            Some(_) if f.maps_read <= 1 => ", so read every level first".into(),
            Some(_) => format!(" in all of {} lines", of.their),
            None => format!(", so find {} lines first", of.their),
        };
        format!("Needs {} with words. There {} {has}{how}.", long(needs), if with_words == 0 { "is" } else { "are" })
    });
    let cannot = f.standing.train.as_ref().err().cloned();
    if let Some(l) = &f.standing.learnt {
        card.mark = Mark::Done;
        card.words = format!("Learnt: {l}.");
    } else if let Some(why) = jobs.failed.get("train") {
        card.mark = Mark::Warning;
        card.words = why.clone();
    } else if let Some(s) = &short {
        card.words = s.clone();
    } else {
        card.words = format!("{} with words, which is enough.", long(with_words));
    }
    card.buttons.push(Button {
        act: Act::Teach,
        words: if f.standing.learnt.is_some() { "Teach it again" } else { "Teach it" }.into(),
        does: format!("Let {here} learn how {} {} things, from {} own lines", of.they, of.says, of.their),
        off: cannot.or(short).or_else(|| jobs.off()),
    });
    card
}

fn say(f: &Facts, of: &Pronouns) -> Card {
    let mut card = Card {
        id: "say",
        title: "Say something new".into(),
        mark: Mark::Done,
        words: format!("Ready. Type a line and {} {} it.", of.they, of.says),
        progress: None,
        count: None,
        clip: None,
        left: None,
        buttons: Vec::new(),
    };
    let announcer = f.status.is_announcer();
    match &f.standing.say {
        Ok(()) => {
            if announcer {
                card.words = "Ready. Fish Audio says these lines, with your own key: the words you type are sent to it, and nothing else.".into();
            }
            card.buttons.push(Button {
                act: Act::Write,
                words: "Write a line".into(),
                does: "Go to Lines and start a new line".into(),
                off: None,
            });
        }
        Err(why) if announcer => {
            card.mark = Mark::Warning;
            card.words = format!("Fish Audio says these lines, with your own key. {why}");
            card.buttons.push(Button {
                act: Act::LookAgain,
                words: "Look again".into(),
                does: "Look for the key again".into(),
                off: None,
            });
        }
        // Nothing here can speak at all: what can is named, and it is the
        // user who turns to it.
        Err(why) if f.standing.train.is_err() => {
            card.mark = Mark::Warning;
            card.words = format!("{}. The announcer can, through Fish Audio, with your own key.", why.trim_end_matches('.'));
            card.buttons.push(Button {
                act: Act::Announcer,
                words: "Use the announcer".into(),
                does: "Go to the announcer, whose lines Fish Audio says".into(),
                off: None,
            });
        }
        Err(why) => {
            card.mark = Mark::Waiting;
            card.words = format!("{}.", why.trim_end_matches('.'));
        }
    }
    card
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Every voice's id: the game's, then the user's own.
    pub fn voice_ids(&self) -> Vec<String> {
        CHARACTERS.iter().map(|c| c.id.to_owned()).chain(self.own_voices()).collect()
    }

    /// The voices by name, for the list.
    pub fn voice_people(&mut self) -> Arc<[Person]> {
        if let Some((at, people)) = &self.voices.facts.people
            && at.elapsed() < HOLDS
        {
            return people.clone();
        }
        let own = self.own_voices();
        let people: Arc<[Person]> = self
            .voice_ids()
            .into_iter()
            .filter_map(|id| Some(Person { name: self.voice_name(&id)?, own: own.contains(&id), id }))
            .collect();
        self.voices.facts.people = Some((Instant::now(), people.clone()));
        people
    }

    /// What is known of `voice`; `None` for what is no voice.
    pub fn voice_facts(&mut self, voice: &str) -> Option<Arc<Facts>> {
        let holds = if voice == ANNOUNCER { KEY_HOLDS } else { HOLDS };
        if let Some((at, f)) = self.voices.facts.of.get(voice)
            && at.elapsed() < holds
        {
            return Some(f.clone());
        }
        let status = self.voice_status(voice)?;
        let dir = self.voices_dir().join(voice);
        let lines = if voice == ANNOUNCER { None } else { dataset::read_manifest(&dir.join(dataset::MANIFEST)).ok() };
        let maps_read = std::fs::read(dir.join(dataset::SUMMARY))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v["maps_read"].as_u64())
            .unwrap_or(0) as usize;
        let facts = Arc::new(Facts {
            status,
            standing: self.voice_maker(engine_of(voice)).standing(voice),
            summary: lines.as_deref().map(dataset::summarize),
            all_ms: lines.iter().flatten().map(|l| l.duration_ms).sum(),
            maps_read,
        });
        self.voices.facts.of.insert(voice.to_owned(), (Instant::now(), facts.clone()));
        Some(facts)
    }

    /// Forgets what was seen of `voice`, so that it is looked at again.
    pub fn voice_look_again(&mut self, voice: &str) {
        self.voices.facts.of.remove(voice);
    }

    /// Looks at the voices again: a file of one changed.
    pub(super) fn voices_changed(&mut self) {
        self.voices.facts = FactsKept { busy: self.voices.facts.busy, ..FactsKept::default() };
        self.voices.level.sort_again();
    }

    /// Looks at the voices again when a job has ended.
    pub(super) fn poll_voice_jobs(&mut self) {
        let busy = self.voices.is_busy();
        if self.voices.facts.busy && !busy {
            self.voices_changed();
        }
        self.voices.facts.busy = busy;
    }

    fn voice_jobs(&self, voice: &str) -> Jobs {
        let now = self.voices.running_job();
        Jobs {
            mine: now.as_ref().is_some_and(|(of, _)| of.as_deref() == Some(voice)),
            now: now.map(|(_, j)| j),
            failed: self
                .voices
                .failures(voice)
                .into_iter()
                .map(|(kind, why)| (kind, readable(&why)))
                .collect(),
        }
    }

    /// The steps of `voice`; `None` for what is no voice.
    pub fn voice_setup(&mut self, voice: &str) -> Option<SetUp> {
        let facts = self.voice_facts(voice)?;
        let of = pronouns(voice);
        let (level, here) = {
            let l = self.voice_level();
            (l.map().is_some(), l.count(voice))
        };
        let jobs = self.voice_jobs(voice);
        let (cards, note) = if facts.status.is_announcer() {
            (
                vec![say(&facts, &of)],
                words::fixed("The key stays in your Keychain. The game's own announcer lines are never sent anywhere.").to_owned(),
            )
        } else {
            (
                vec![
                    find(&facts, &of, here, level, &jobs),
                    write_down(&facts, &of, &jobs),
                    teach(&facts, &of, &jobs),
                    say(&facts, &of),
                ],
                format!(
                    "{} lines, what is written down and what is learnt stay on {}. None of it goes in a package except the lines you keep.",
                    cap(of.their),
                    words::this_computer()
                ),
            )
        };
        Some(SetUp { voice: voice.to_owned(), cards, note })
    }

    /// Finds `voice`'s lines, on every level or on the one that is open.
    /// The job, or `None` when it was read here and now.
    pub fn voice_read(&mut self, voice: &str, every: bool) -> Result<Option<u64>, VoiceError> {
        if voice == ANNOUNCER {
            return Err(VoiceError::Invalid("Fish Audio has its own voice for the announcer: there is nothing to read".into()));
        }
        let maps = if every {
            None
        } else {
            let map = self.voice_level().map().map(str::to_owned);
            Some(vec![map.ok_or_else(|| VoiceError::Setup("no level is open: open one first".into()))?])
        };
        if let Some(job) = self.start_dataset(voice, maps.clone())? {
            self.poll_voice_jobs();
            return Ok(Some(job));
        }
        let options = Options { maps, ..Options::default() };
        self.voice_dataset_build(BuildParams { character: voice.to_owned(), options, ..BuildParams::default() })?;
        self.voices_changed();
        Ok(None)
    }

    /// Writes down what `voice` says in the lines that have no words. The
    /// job, or `None` when every line has.
    pub fn voice_listen(&mut self, voice: &str) -> Result<Option<u64>, VoiceError> {
        dataset::check_id(voice)?;
        if !self.voices_dir().join(voice).join(dataset::MANIFEST).is_file() {
            return Err(VoiceError::Setup(format!("{voice}'s lines were not read yet: voice.read finds them")));
        }
        let job = self.start_asr_if_pending(voice)?;
        self.poll_voice_jobs();
        Ok(job)
    }

    /// Stops the step that runs, whosever it is. True when one was told to
    /// stop; fetching the model every voice shares runs to its end.
    pub fn voice_stop_job(&mut self) -> bool {
        let Some((of, _)) = self.voices.running_job() else { return false };
        // A setup that `voice.newline.setup` started ends with its job.
        if let Some(c) = &of
            && self.new_line_cancel(c)
        {
            return true;
        }
        self.voices.stop_running()
    }
}

impl SetUp {
    pub fn json(&self) -> Value {
        json!({
            "voice": self.voice,
            "steps": self.cards.iter().map(|c| json!({
                "id": c.id,
                "title": c.title,
                "state": c.mark.id(),
                "words": c.words,
                "progress": c.progress,
                "count": c.count,
                "left": c.left,
                "at": c.clip.as_ref().map(|h| json!({"name": h.name, "text": h.text, "duration_ms": h.duration_ms})),
                "actions": c.buttons.iter().map(|b| json!({
                    "id": b.act.id(), "words": b.words, "call": b.act.call(), "off": b.off,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "note": self.note,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_said_as_people_say_them() {
        assert_eq!(long(348_000), "5 minutes 48 seconds");
        assert_eq!(long(61_000), "1 minute 1 second");
        assert_eq!(long(600_000), "10 minutes");
        assert_eq!(long(900), "1 second");
    }

    #[test]
    fn the_time_left_is_told_once_there_is_a_pace() {
        let s = Duration::from_secs;
        assert_eq!(time_left(s(1), 5, 100), None, "too soon to tell");
        assert_eq!(time_left(s(60), 0, 100), None);
        assert_eq!(time_left(s(60), 41, 49).as_deref(), Some("About a minute left"));
        assert_eq!(time_left(s(60), 20, 40).as_deref(), Some("About 2 minutes left"));
        assert_eq!(time_left(s(60), 90, 2).as_deref(), Some("Less than a minute left"));
        assert_eq!(time_left(s(3600), 10, 40).as_deref(), Some("About 4 hours left"));
    }
}
