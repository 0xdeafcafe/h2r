//! Teaching a voice from its own lines: which are fit to learn from, how
//! long it learns, the same three lines heard along the way, and the point
//! of it that is kept. What is a line's fault and what is on disk are the
//! `voice-teach` crate's; the learning is `voice-f5`'s ([`crate::voice::f5`]).
//! docs/apps/studio/design/voice-teach.md; `voice.teach.*`, `voice.samples`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use voice_teach::{Ask, Choices, Heard as Measured, Kept, Ready, Run, Spoken, State, Why, choice, judge, measure, run};

use super::App;
use super::audition::Clip;
use super::voice_setup::{left_of, long};
use super::voices::{ANNOUNCER, CANCELLED, ENVELOPE, JobView, envelope, loss_of};
use crate::voice::clone::TRAINED;
use crate::voice::dataset::{self, Line, TextFrom};
use crate::voice::maker::{Hear, Lesson};
use crate::voice::sidecar::{Backend, no_base};
use crate::voice::{Engine, Pcm, VoiceError, audio, f5, readable, write_atomic};

/// How long what was read of the disk holds.
const HOLDS: Duration = Duration::from_secs(1);
/// The silence between a real line and what is heard after it.
pub(crate) const GAP_MS: usize = 350;
/// Steps of Undo that are kept.
const STEPS_BACK: usize = 100;
/// The lines it learns from, as the program reads them.
const MANIFEST: &str = "train.jsonl";

/// What was heard of a line.
#[derive(Clone, Debug)]
struct Sound {
    envelope: Vec<u8>,
    measured: Option<Measured>,
}

type Sounds = Arc<Mutex<HashMap<String, Sound>>>;

fn listen(path: &Path) -> Sound {
    match std::fs::read(path).ok().and_then(|b| audio::read_wav(&b).ok()) {
        Some(p) => Sound { envelope: envelope(&p.samples, ENVELOPE), measured: Some(measure(&p.samples, p.rate)) },
        None => Sound { envelope: Vec::new(), measured: None },
    }
}

/// Listens to each of `lines` that was not listened to.
fn listen_to(lines: &[(String, PathBuf)], to: &Weak<Mutex<HashMap<String, Sound>>>) {
    for (id, path) in lines {
        // Nobody asks about this voice any more.
        let Some(sounds) = to.upgrade() else { return };
        if sounds.lock().is_ok_and(|s| s.contains_key(id)) {
            continue;
        }
        let sound = listen(path);
        if let Ok(mut s) = sounds.lock() {
            s.insert(id.clone(), sound);
        }
    }
}

/// What is wrong with each of `lines`, by what was heard of them so far.
fn judged(lines: &[Line], sounds: &HashMap<String, Sound>) -> Vec<Option<Why>> {
    let spoken: Vec<Spoken<'_>> = lines
        .iter()
        .map(|l| Spoken {
            text: l.text.as_deref(),
            silent: l.text_from == TextFrom::None,
            ms: l.duration_ms,
            lufs: l.lufs,
            heard: sounds.get(&l.id).and_then(|s| s.measured),
        })
        .collect();
    judge(&spoken)
}

/// A line it can learn from.
#[derive(Clone, Debug)]
pub struct Taught {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub words: Option<String>,
    pub ms: u64,
    pub envelope: Vec<u8>,
    /// Why it is left out, unless it is ticked all the same.
    pub why: Option<Why>,
    pub on: bool,
}

/// One of the three lines, as it was said after some step.
#[derive(Clone, Debug)]
pub struct Take {
    pub path: PathBuf,
    pub ms: u64,
    pub envelope: Vec<u8>,
}

/// What it sounded like after `step`.
#[derive(Clone, Debug)]
pub struct Stop {
    pub step: u64,
    pub takes: Vec<Option<Take>>,
    /// There is something to keep: before the first step there is not.
    pub learnt: bool,
}

/// Where the teaching of a voice is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The voice it starts from is to be fetched, or is being.
    NoBase,
    /// Its lines are chosen.
    Choosing,
    Learning,
    /// It was stopped, and goes on from there.
    Stopped,
    /// It is done: a point of it is to be picked.
    Done,
}

impl Stage {
    pub fn id(self) -> &'static str {
        match self {
            Stage::NoBase => "no model",
            Stage::Choosing => "choosing",
            Stage::Learning => "learning",
            Stage::Stopped => "stopped",
            Stage::Done => "done",
        }
    }
}

/// All there is to show of a voice that is taught.
#[derive(Clone, Debug)]
pub struct Board {
    pub voice: String,
    pub name: String,
    pub stage: Stage,
    pub lines: Arc<[Taught]>,
    pub ready: Ready,
    /// How long the ticked lines have to be together.
    pub needs_ms: u64,
    /// The lines that were listened to, to say what is wrong with them.
    pub listened: usize,
    pub choices: Choices,
    pub run: Option<Run>,
    pub stops: Arc<[Stop]>,
    pub kept: Arc<[Kept]>,
    /// The kept one that says new lines.
    pub in_use: Option<String>,
    /// The learning, or the fetching, that runs for it.
    pub job: Option<JobView>,
    /// How long that has left.
    pub left: Option<String>,
    /// Why the last one of them failed.
    pub failed: Option<String>,
    /// Why nothing here can teach it.
    pub cannot: Option<String>,
    /// Why it cannot be taught now, that or another reason.
    pub off: Option<String>,
    /// The real line that each is heard beside, which they copy.
    pub real: Option<Taught>,
}

impl Board {
    /// The step it is at, and of how many.
    pub fn at(&self) -> (u64, u64) {
        let of = self.run.as_ref().map_or(0, |r| r.ask.steps);
        let step = match &self.job {
            Some(j) if j.progress.stage == "train" => j.progress.done,
            _ => self.run.as_ref().map_or(0, |r| r.step),
        };
        (step, of)
    }

    /// The point it was heard at last, that can be kept.
    pub fn newest(&self) -> Option<u64> {
        self.stops.iter().rev().find(|s| s.learnt).map(|s| s.step)
    }

    pub fn json(&self) -> Value {
        let (step, of) = self.at();
        json!({
            "voice": self.voice,
            "state": self.stage.id(),
            "step": step,
            "steps": of,
            "progress": self.job.as_ref().map(|j| json!({"stage": j.progress.stage, "done": j.progress.done, "total": j.progress.total})),
            "saying": self.job.as_ref().and_then(|j| j.feed.saying).map(|(n, of)| json!({"line": n, "of": of})),
            "left": self.left,
            "failed": self.failed,
            "off": self.off,
            "ready": {"lines": self.ready.lines, "of": self.ready.of, "ms": self.ready.ms, "needs_ms": self.needs_ms, "listened": self.listened},
            "say": self.choices.say,
            "asked": {"steps": self.choices.steps(self.ready.lines), "every": self.choices.every(self.ready.lines)},
            "kept": self.kept.iter().map(|k| json!({
                "id": k.id, "step": k.step, "lines": k.lines, "ms": k.ms, "began": k.began, "bytes": k.bytes,
                "in_use": self.in_use.as_deref() == Some(k.id.as_str()),
            })).collect::<Vec<_>>(),
            "model": {"name": "F5", "bytes": f5::base_bytes(), "terms": f5::TERMS, "here": self.stage != Stage::NoBase},
        })
    }

    pub fn lines_json(&self) -> Vec<Value> {
        self.lines
            .iter()
            .map(|l| json!({"id": l.id, "name": l.name, "words": l.words, "ms": l.ms, "on": l.on, "why": l.why.map(Why::words)}))
            .collect()
    }
}

/// A change to what a voice is taught with. Each is a step of Undo.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// The line with this id, ticked or not.
    Tick(String, bool),
    /// The line it says each time, from 0, and its words.
    Say(usize, String),
    /// `None` is as many as fit the lines.
    Steps(Option<u64>),
    Every(Option<u64>),
}

/// How a teaching begins.
#[derive(Clone, Copy, Debug, Default)]
pub struct How {
    /// From the start, though one was stopped.
    pub again: bool,
    pub steps: Option<u64>,
    pub min_minutes: Option<f64>,
    /// What it ends with says the voice's lines, with nobody asked.
    pub use_it: bool,
}

/// What was read of the disk.
struct Disk {
    at: Instant,
    run: Option<Run>,
    stops: Arc<[Stop]>,
    kept: Arc<[Kept]>,
    in_use: Option<String>,
}

/// The voice that is looked at.
struct Desk {
    voice: String,
    /// When its lines were written.
    stamp: Option<SystemTime>,
    raw: Arc<[Line]>,
    lines: Arc<[Taught]>,
    /// The one of the ticked lines that is copied at each point.
    real: Option<Taught>,
    sounds: Sounds,
    /// How many sounds there were when they were judged last, and how many
    /// of the lines have one.
    judged: usize,
    listened: usize,
    choices: Choices,
    back: Vec<(&'static str, Choices)>,
    forth: Vec<(&'static str, Choices)>,
    disk: Option<Disk>,
    takes: HashMap<PathBuf, Take>,
}

impl Desk {
    fn judge(&mut self) {
        let Ok(sounds) = self.sounds.lock() else { return };
        self.judged = sounds.len();
        self.listened = self.raw.iter().filter(|l| sounds.contains_key(&l.id)).count();
        let whys = judged(&self.raw, &sounds);
        self.lines = self
            .raw
            .iter()
            .zip(whys)
            .map(|(l, why)| Taught {
                id: l.id.clone(),
                name: dataset::leaf(&l.source_tag).to_owned(),
                path: l.path.clone(),
                words: l.text.clone(),
                ms: l.duration_ms,
                envelope: sounds.get(&l.id).map(|s| s.envelope.clone()).unwrap_or_default(),
                why,
                on: self.choices.on(&l.id, why),
            })
            .collect();
        let ticked: Vec<Line> = self.raw.iter().zip(self.lines.iter()).filter(|(_, l)| l.on).map(|(r, _)| r.clone()).collect();
        self.real = dataset::pick_reference(&ticked, None).ok().and_then(|r| self.lines.iter().find(|l| l.id == r.id).cloned());
    }

    fn ready(&self) -> Ready {
        self.choices.ready(self.lines.iter().map(|l| (l.id.as_str(), l.why, l.ms)))
    }

    fn read_disk(&mut self, model: &Path) {
        let run = run::read(model);
        let mut takes = HashMap::new();
        let mut take = |path: &PathBuf| {
            let had = self.takes.remove(path).or_else(|| {
                let p = std::fs::read(path).ok().and_then(|b| audio::read_wav(&b).ok())?;
                let ms = p.samples.len() as u64 * 1000 / u64::from(p.rate.max(1));
                Some(Take { path: path.clone(), ms, envelope: envelope(&p.samples, ENVELOPE) })
            })?;
            takes.insert(path.clone(), had.clone());
            Some(had)
        };
        let points = run.iter().flat_map(|r| &r.points);
        let stops = points
            .map(|p| Stop { step: p.step, takes: p.takes.iter().map(|t| t.as_ref().and_then(&mut take)).collect(), learnt: p.adapter.is_some() })
            .collect();
        self.takes = takes;
        let kept: Arc<[Kept]> = run::kept(model).into();
        let used = used(model);
        let in_use = kept.iter().find(|k| Some(&k.adapter) == used.as_ref()).map(|k| k.id.clone());
        self.disk = Some(Disk { at: Instant::now(), run, stops, kept, in_use });
    }
}

/// The weights that say a voice's lines.
fn used(model: &Path) -> Option<PathBuf> {
    let v: Value = serde_json::from_slice(&std::fs::read(model.join(TRAINED)).ok()?).ok()?;
    v["checkpoint"].as_str().map(PathBuf::from)
}

/// Writes down that the kept point `k` says the voice's lines.
fn use_kept(model: &Path, b: Backend, k: &Kept) -> Result<Value, VoiceError> {
    let record = json!({
        "backend": b.id(),
        "checkpoint": k.adapter.display().to_string(),
        "steps": k.step,
        "lines": k.lines,
        "minutes": (k.ms as f64 / 6_000.0).round() / 10.0,
    });
    write_atomic(&model.join(TRAINED), record.to_string().as_bytes())?;
    Ok(record)
}

/// Teaching, in the [`App`].
#[derive(Default)]
pub struct Teaching {
    desk: Option<Desk>,
}

fn too_few(ready: Ready, needs_ms: u64) -> Option<String> {
    (ready.ms < needs_ms).then(|| {
        let has = if ready.lines == 0 { "No line is ticked".to_owned() } else { format!("Only {} are ticked", long(ready.ms)) };
        format!("{has}. It needs {}", long(needs_ms))
    })
}

fn wav(path: &Path) -> Result<Pcm, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    audio::read_wav(&bytes).map_err(|e| e.to_string())
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    fn teach_desk(&mut self, voice: &str) -> Option<&mut Desk> {
        if voice == ANNOUNCER || dataset::check_id(voice).is_err() {
            return None;
        }
        let dir = self.voice_dir(voice);
        let manifest = dir.join(dataset::MANIFEST);
        let stamp = std::fs::metadata(&manifest).and_then(|m| m.modified()).ok();
        if self.voices.teach.desk.as_ref().is_none_or(|d| d.voice != voice || d.stamp != stamp) {
            let raw: Arc<[Line]> = dataset::read_manifest(&manifest).unwrap_or_default().into();
            // The words can change without the sounds: what was heard stays.
            let old = self.voices.teach.desk.take().filter(|d| d.voice == voice);
            let sounds: Sounds = old.as_ref().map(|d| d.sounds.clone()).unwrap_or_default();
            let choices = match old {
                Some(d) => d.choices,
                None => match std::fs::read_to_string(dir.join(choice::FILE)).map(|t| Choices::read(&t)) {
                    Ok(Ok(c)) => c,
                    Ok(Err(why)) => {
                        self.error(format!("{}: {why}. Its lines are ticked as they were judged", dir.join(choice::FILE).display()));
                        Choices::default()
                    }
                    Err(_) => Choices::default(),
                },
            };
            let todo: Vec<_> = raw.iter().map(|l| (l.id.clone(), l.path.clone())).collect();
            let to = Arc::downgrade(&sounds);
            let started = std::thread::Builder::new().name("voice-judge".into()).spawn(move || listen_to(&todo, &to));
            if let Err(e) = started {
                self.error(format!("The lines cannot be listened to: {e}"));
            }
            let mut desk = Desk {
                voice: voice.to_owned(),
                stamp,
                raw,
                lines: Arc::from([]),
                real: None,
                sounds,
                judged: 0,
                listened: 0,
                choices,
                back: Vec::new(),
                forth: Vec::new(),
                disk: None,
                takes: HashMap::new(),
            };
            desk.judge();
            self.voices.teach.desk = Some(desk);
        }
        let model = dir.join("model");
        let desk = self.voices.teach.desk.as_mut()?;
        if desk.sounds.lock().is_ok_and(|s| s.len() != desk.judged) {
            desk.judge();
        }
        if desk.disk.as_ref().is_none_or(|d| d.at.elapsed() >= HOLDS) {
            desk.read_disk(&model);
        }
        Some(desk)
    }

    /// The teaching of `voice` as it stands; `None` for one that has none:
    /// the announcer, and what is no voice.
    pub fn voice_board(&mut self, voice: &str) -> Option<Board> {
        let name = self.voice_name(voice)?;
        let facts = self.voice_facts(voice)?;
        let needs_base = self.voices.clone.launcher().needs_base();
        let running = self.voices.running_job();
        let mine = |kind: &str| running.as_ref().filter(|(of, j)| j.kind == kind && (kind == "base" || of.as_deref() == Some(voice))).map(|(_, j)| j.clone());
        let (learning, fetching) = (mine("train"), mine("base"));
        let failures = self.voices.failures(voice);
        let desk = self.teach_desk(voice)?;
        let disk = desk.disk.as_ref()?;
        let stage = match &disk.run {
            _ if learning.is_some() => Stage::Learning,
            _ if needs_base => Stage::NoBase,
            Some(r) if r.state == State::Done => Stage::Done,
            Some(_) => Stage::Stopped,
            None => Stage::Choosing,
        };
        let ready = desk.ready();
        let needs_ms = (facts.standing.needs_minutes * 60_000.0) as u64;
        let listened = desk.listened;
        let cannot = facts.standing.train.as_ref().err().cloned();
        let off = cannot.clone().or_else(|| (running.is_some() && learning.is_none() && fetching.is_none()).then(|| "Something else is running. It can start when that is done, or is stopped".to_owned())).or_else(|| {
            (stage == Stage::Choosing || stage == Stage::Done).then(|| {
                if desk.raw.is_empty() {
                    Some("It has no lines yet. Set up finds them".to_owned())
                } else if listened < desk.raw.len() {
                    Some(format!("Its lines are being listened to, {listened} of {}", desk.raw.len()))
                } else {
                    too_few(ready, needs_ms)
                }
            })?
        });
        let kind = if needs_base { "base" } else { "train" };
        let failed = failures.into_iter().find(|(k, _)| *k == kind).map(|(_, why)| readable(&why));
        let job = learning.or(fetching);
        Some(Board {
            voice: voice.to_owned(),
            name,
            stage,
            lines: desk.lines.clone(),
            ready,
            needs_ms,
            listened,
            choices: desk.choices.clone(),
            run: disk.run.clone(),
            stops: disk.stops.clone(),
            kept: disk.kept.clone(),
            in_use: disk.in_use.clone(),
            left: job.as_ref().and_then(left_of),
            job,
            failed,
            cannot,
            off,
            real: desk.real.clone(),
        })
    }

    /// Changes what `voice` is taught with: one step of Undo.
    pub fn voice_teach_set(&mut self, voice: &str, change: Change) -> Result<(), VoiceError> {
        let desk = self.teach_desk(voice).ok_or_else(|| VoiceError::Invalid("This voice is not taught here".into()))?;
        let mut to = desk.choices.clone();
        let within = |what: &str, n: u64, most: std::ops::RangeInclusive<u64>| {
            if most.contains(&n) { Ok(n) } else { Err(VoiceError::Invalid(format!("{what}: {} to {}", most.start(), most.end()))) }
        };
        let name = match change {
            Change::Tick(id, on) => {
                let why = desk.lines.iter().find(|l| l.id == id).ok_or_else(|| VoiceError::Invalid(format!("no line {id}")))?.why;
                to.tick(&id, why, on).map_err(VoiceError::Invalid)?;
                if on { "tick the line" } else { "leave out the line" }
            }
            Change::Say(n, words) => {
                choice::say_fits(&words).map_err(VoiceError::Invalid)?;
                let one = to.say.get_mut(n).ok_or_else(|| VoiceError::Invalid("It says three lines each time".into()))?;
                *one = words.trim().to_owned();
                "change what it says each time"
            }
            Change::Steps(n) => {
                to.steps = n.map(|n| within("Steps", n, choice::STEPS)).transpose()?;
                "change the steps"
            }
            Change::Every(n) => {
                to.every = n.map(|n| within("Hear it every", n, choice::EVERIES)).transpose()?;
                "change how often it is heard"
            }
        };
        if to == desk.choices {
            return Ok(());
        }
        let before = std::mem::replace(&mut desk.choices, to);
        desk.back.push((name, before));
        if desk.back.len() > STEPS_BACK {
            desk.back.remove(0);
        }
        desk.forth.clear();
        desk.judge();
        self.write_choices(voice)
    }

    fn write_choices(&mut self, voice: &str) -> Result<(), VoiceError> {
        let file = self.voice_dir(voice).join(choice::FILE);
        let text = self.voices.teach.desk.as_ref().map(|d| d.choices.text()).unwrap_or_default();
        write_atomic(&file, text.as_bytes())
    }

    /// The desk of the voice in front.
    fn front_desk(&self) -> Option<&Desk> {
        let desk = self.voices.teach.desk.as_ref()?;
        (self.voices.doc.as_deref() == Some(desk.voice.as_str())).then_some(desk)
    }

    pub(super) fn teach_can(&self) -> (bool, bool) {
        self.front_desk().map_or((false, false), |d| (!d.back.is_empty(), !d.forth.is_empty()))
    }

    pub(super) fn teach_steps(&self, undo: bool, most: usize) -> Vec<String> {
        let steps = self.front_desk().map(|d| if undo { &d.back } else { &d.forth });
        steps.into_iter().flatten().rev().take(most).map(|(name, _)| (*name).to_owned()).collect()
    }

    /// Takes the last change back, or makes it again. False with none.
    pub(super) fn teach_step(&mut self, undo: bool) -> bool {
        let Some(voice) = self.front_desk().map(|d| d.voice.clone()) else { return false };
        let Some(desk) = &mut self.voices.teach.desk else { return false };
        let (from, to) = if undo { (&mut desk.back, &mut desk.forth) } else { (&mut desk.forth, &mut desk.back) };
        let Some((name, choices)) = from.pop() else { return false };
        to.push((name, std::mem::replace(&mut desk.choices, choices)));
        desk.judge();
        if let Err(e) = self.write_choices(&voice) {
            self.error(e.readable());
        }
        true
    }

    fn look_at_teaching_again(&mut self, voice: &str) {
        if let Some(d) = &mut self.voices.teach.desk {
            d.disk = None;
        }
        self.voice_look_again(voice);
    }

    /// Fetches the voice that every one starts from. The job, or `None` when
    /// it is here.
    pub fn voice_teach_fetch(&mut self, voice: &str) -> Result<Option<u64>, VoiceError> {
        let launcher = self.voices.clone.launcher().clone();
        if !launcher.needs_base() {
            return Ok(None);
        }
        launcher.teaches(self.voices.backend())?;
        let job = self.voices.start("base", Some(voice), move |on, ctl| {
            launcher.fetch_base(on, &|stop| ctl.stop_with(stop))?;
            Ok(json!({"bytes": f5::base_bytes()}))
        })?;
        self.poll_voice_jobs();
        Ok(Some(job))
    }

    /// Teaches `voice` from its ticked lines, or goes on with one that was
    /// stopped. What is learnt is heard along the way and waits to be picked.
    pub fn voice_teach_start(&mut self, voice: &str, how: How) -> Result<Value, VoiceError> {
        dataset::check_id(voice)?;
        let b = self.voices.backend();
        let launcher = self.voices.clone.launcher().clone();
        launcher.teaches(b)?;
        if launcher.needs_base() {
            return Err(VoiceError::Setup(no_base().into()));
        }
        if let Some((_, j)) = self.voices.running_job() {
            return Err(VoiceError::Busy(format!("{} is still running: voice.dataset.status shows it", j.kind)));
        }
        let dir = self.voice_dir(voice);
        let lines = dataset::read_manifest(&dir.join(dataset::MANIFEST))
            .map_err(|_| VoiceError::Setup(format!("{voice} has no dataset yet: build it first (voice.dataset.build)")))?;
        let model = dir.join("model");
        let going = run::read(&model).filter(|r| !how.again && r.state == State::Begun);
        let need = how.min_minutes.unwrap_or(super::voices::MIN_TRAIN_MINUTES);
        let needs_ms = (need * 60_000.0) as u64;
        if going.is_none() {
            let s = dataset::summarize(&lines);
            if s.minutes() < need {
                return Err(VoiceError::Setup(format!(
                    "{voice}'s dataset has {} minutes of speech with text ({} lines, {} waiting for transcription); a fine-tune needs {need}",
                    s.minutes(),
                    s.usable,
                    s.pending_asr
                )));
            }
        }
        let desk = self.teach_desk(voice).ok_or_else(|| VoiceError::Invalid("This voice is not taught here".into()))?;
        let (choices, sounds, seen) = (desk.choices.clone(), desk.sounds.clone(), desk.ready());
        if going.is_none()
            && desk.listened == desk.raw.len()
            && let Some(why) = too_few(seen, needs_ms)
        {
            return Err(VoiceError::Setup(why));
        }
        let (count, ms) = going.as_ref().map_or((seen.lines, seen.ms), |r| (r.ask.lines, r.ask.ms));
        let resumed = going.as_ref().map(|r| r.step);
        let maker = self.voice_maker(Engine::Clone);
        let of = voice.to_owned();
        let id = self.voices.start("train", Some(voice), move |on, ctl| {
            let manifest = model.join(MANIFEST);
            let ask = match going {
                Some(run) => run.ask,
                None => {
                    let todo: Vec<_> = lines.iter().map(|l| (l.id.clone(), l.path.clone())).collect();
                    listen_to(&todo, &Arc::downgrade(&sounds));
                    let whys = judged(&lines, &*sounds.lock().map_err(|_| VoiceError::Io("what was heard of the lines".into()))?);
                    let ticked: Vec<Line> = lines.into_iter().zip(whys).filter(|(l, why)| choices.on(&l.id, *why)).map(|(l, _)| l).collect();
                    let ready = Ready { lines: ticked.len(), of: ticked.len(), ms: ticked.iter().map(|l| l.duration_ms).sum() };
                    if let Some(why) = too_few(ready, needs_ms.max(1)) {
                        return Err(VoiceError::Setup(why));
                    }
                    let steps = how.steps.unwrap_or_else(|| choices.steps(ready.lines));
                    let ask = Ask {
                        steps,
                        every: choices.every(ready.lines).min(steps).max(1),
                        lines: ready.lines,
                        ms: ready.ms,
                        say: choices.say.to_vec(),
                        began: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
                    };
                    run::begin(&model, &ask).map_err(|e| VoiceError::Io(format!("{}: {e}", model.display())))?;
                    dataset::write_manifest(&manifest, &ticked)?;
                    ask
                }
            };
            ctl.per_epoch(ask.lines as u64);
            // The same line is copied at every point, and when it goes on.
            let copies = dataset::read_manifest(&manifest)?;
            let like = dataset::pick_reference(&copies, None)?.path.file_name().map(|n| n.to_string_lossy().into_owned());
            let lesson = Lesson {
                voice: of,
                manifest,
                out: model.join(run::OUT),
                steps: Some(ask.steps),
                hear: Some(Hear { words: model.join(run::WORDS), every: ask.every, like }),
            };
            let mut heard = |p: &crate::voice::sidecar::Progress| {
                if p.stage == "hear" {
                    // The steps stand still while it speaks.
                    return ctl.saying(Some((p.done, p.total)));
                }
                ctl.saying(None);
                if p.stage == "train"
                    && let Some(loss) = loss_of(p)
                {
                    ctl.loss(p.done, loss);
                }
                on(p);
            };
            maker.train(&lesson, &mut heard, &|stop| ctl.stop_with(stop))?;
            if ctl.cancelled() {
                return Err(VoiceError::Model(CANCELLED.into()));
            }
            if how.use_it {
                let kept = run::keep(&model, ask.steps).map_err(VoiceError::Io)?;
                return use_kept(&model, b, &kept);
            }
            Ok(json!({"backend": b.id(), "steps": ask.steps, "lines": ask.lines, "minutes": (ask.ms as f64 / 6_000.0).round() / 10.0}))
        })?;
        self.look_at_teaching_again(voice);
        self.poll_voice_jobs();
        Ok(json!({
            "job": id,
            "state": "running",
            "character": voice,
            "backend": b.id(),
            "lines": count,
            "minutes": (ms as f64 / 6_000.0).round() / 10.0,
            "goes_on_from": resumed,
        }))
    }

    /// Stops the learning of `voice`, or what is fetched for it. True when
    /// one was told to.
    pub fn voice_teach_stop(&mut self, voice: &str) -> bool {
        let mine = self.voices.running_job().is_some_and(|(of, j)| matches!(j.kind, "train" | "base") && of.as_deref() == Some(voice));
        let stopped = mine && self.voice_stop_job();
        if stopped {
            self.look_at_teaching_again(voice);
        }
        stopped
    }

    /// Keeps what `voice` had learnt by `step`, and says its lines with it.
    pub fn voice_teach_keep(&mut self, voice: &str, step: u64) -> Result<Kept, VoiceError> {
        dataset::check_id(voice)?;
        let model = self.voice_dir(voice).join("model");
        let kept = run::keep(&model, step).map_err(VoiceError::Invalid)?;
        use_kept(&model, self.voices.backend(), &kept)?;
        self.look_at_teaching_again(voice);
        Ok(kept)
    }

    /// Says `voice`'s lines with the kept point `id`.
    pub fn voice_teach_use(&mut self, voice: &str, id: &str) -> Result<Kept, VoiceError> {
        dataset::check_id(voice)?;
        let model = self.voice_dir(voice).join("model");
        let kept = run::kept(&model).into_iter().find(|k| k.id == id).ok_or_else(|| VoiceError::Invalid(format!("nothing kept is called {id}")))?;
        use_kept(&model, self.voices.backend(), &kept)?;
        self.look_at_teaching_again(voice);
        Ok(kept)
    }

    /// Removes the kept point `id` from this computer. The one in use is let
    /// go of first: the voice then copies its lines, as before it learnt.
    pub fn voice_teach_remove(&mut self, voice: &str, id: &str) -> Result<(), VoiceError> {
        dataset::check_id(voice)?;
        let model = self.voice_dir(voice).join("model");
        let kept = run::kept(&model).into_iter().find(|k| k.id == id).ok_or_else(|| VoiceError::Invalid(format!("nothing kept is called {id}")))?;
        if used(&model).as_ref() == Some(&kept.adapter) {
            let file = model.join(TRAINED);
            std::fs::remove_file(&file).map_err(|e| VoiceError::Io(format!("{}: {e}", file.display())))?;
        }
        run::remove(&model, id).map_err(VoiceError::Io)?;
        self.look_at_teaching_again(voice);
        Ok(())
    }

    /// Plays line `n`, from 0, as it was said after `step`; `real` plays the
    /// real line before it.
    pub fn voice_sample_play(&mut self, voice: &str, step: u64, n: usize, real: bool) -> Result<(), String> {
        let board = self.voice_board(voice).ok_or("This voice is not taught here")?;
        let stop = board.stops.iter().find(|s| s.step == step).ok_or_else(|| format!("It has not been heard after step {step}"))?;
        let take = stop.takes.get(n).and_then(Option::as_ref).ok_or("That line was not said")?;
        let said = wav(&take.path)?;
        let mut pcm = Vec::new();
        if real {
            let line = board.real.as_ref().ok_or("There is no real line to play before it")?;
            let line = wav(&line.path)?;
            pcm = dataset::resample(&line.samples, line.rate, audio::RATE);
            pcm.extend(std::iter::repeat_n(0, audio::RATE as usize * GAP_MS / 1000));
        }
        pcm.extend(dataset::resample(&said.samples, said.rate, audio::RATE));
        self.play_pcm(audio::RATE, pcm)
    }

    /// Plays the line `id` that the voice learns from.
    pub fn voice_taught_play(&mut self, voice: &str, id: &str) -> Result<(), String> {
        let desk = self.teach_desk(voice).ok_or("This voice is not taught here")?;
        let path = desk.lines.iter().find(|l| l.id == id).map(|l| l.path.clone()).ok_or_else(|| format!("no line {id}"))?;
        let line = wav(&path)?;
        self.play_pcm(line.rate, line.samples)
    }

    fn play_pcm(&mut self, rate: u32, pcm: Vec<i16>) -> Result<(), String> {
        self.sound_play_clip(&Clip { rate, channels: 1, pcm: pcm.into() }).map(drop).map_err(|e| e.to_string())
    }
}
