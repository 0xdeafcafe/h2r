//! New lines: a game character says a line that is not on the disc, in
//! its own voice, and the line becomes a sound of the open package. One
//! **draft** is one new line: a character, the text (typed, or written by
//! the Chat), three **takes** of the local clone, and **Keep**. A voice
//! needs a one-time **setup** first (its dataset from the user's disc, the
//! local model, the fine-tune), a chain of the jobs `app::voices` runs.
//! docs/apps/studio/voice-cloning.md, "New lines"; the agent API's
//! `voice.newline.*`; the sound editor's **New line**
//! (`ui/voices/new_line.rs`).
//!
//! Nothing here leaves the machine except the request to the Chat, which
//! carries the character's name, the scene the user wrote and the tag's
//! path, never a dataset line or any audio.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{Value, json};

use super::App;
use super::announcer::{SayParams, Said};
use super::voice_batch::RowState;
use crate::voice::dataset::{self, CHARACTERS, Line};
use crate::voice::{Engine, VoiceError};

/// Takes a **Generate** makes.
pub const TAKES: usize = 3;
/// The most a line is, in characters (the model's limit).
pub const MAX_TEXT: usize = 500;
/// The most variants one answer holds.
pub const MAX_VARIANTS: usize = 12;
/// The data item that records the subtitle of every kept line.
pub const RECORD: &str = "dialogue/new-lines.json";

/// How fast each take is asked: a different pace is a different line.
const SPEEDS: [f32; TAKES] = [1.0, 0.94, 1.06];

// ---------- the Chat ----------

/// Sends one message into the Chat's Rush session. The seam the tests
/// replace.
pub trait ChatSend: Send + Sync {
    fn send(&self, session: &str, text: &str) -> Result<(), String>;
}

/// `rush session send <id>` with the text on stdin.
#[derive(Default)]
pub struct RushSend;

impl ChatSend for RushSend {
    fn send(&self, session: &str, text: &str) -> Result<(), String> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let rush = crate::app::rush_run::find_rush()?;
        let mut cmd = Command::new(rush);
        for k in super::chat_session::inherited_agent_env() {
            cmd.env_remove(k);
        }
        let mut child = cmd
            .args(["session", "send", &super::chat_session::short_id(session)])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("rush session send: {e}"))?;
        child
            .stdin
            .take()
            .ok_or("rush session send: no stdin")?
            .write_all(text.as_bytes())
            .map_err(|e| format!("rush session send: {e}"))?;
        let out = child.wait_with_output().map_err(|e| format!("rush session send: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "rush session send: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    }
}

/// Where a request to the Chat is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Being handed to Rush.
    Sending,
    /// In the Chat's hands: its answer is `voice.newline.offer`.
    Sent,
    Failed(String),
}

// ---------- the voices' one-time setup ----------

/// A step of a voice's one-time setup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Asked, not started.
    Queued,
    /// Building the dataset from the disc; the job (on a worker) when
    /// one runs.
    Dataset(Option<u64>),
    /// The local Whisper writes the text of the clips with none (a job).
    Transcribe(u64),
    /// Installing the local model; the job when one runs.
    Install(Option<u64>),
    /// Fine-tuning the character's clone; the job when one runs.
    Train(Option<u64>),
    Ready,
    Failed(String),
    /// Stopped by its Cancel ([`App::new_line_cancel`]).
    Cancelled,
}

/// The chain's four steps: the word the training view's stepper shows,
/// and what the step is doing.
pub const STEPS: [(&str, &str); 4] = [
    ("Dataset", "building the dataset from your disc"),
    ("Transcribe", "writing out the text of the clips"),
    ("Model", "preparing the local voice model"),
    ("Fine-tune", "fine-tuning the voice"),
];

impl Step {
    /// 1 to 4: where the chain is.
    pub fn number(&self) -> usize {
        match self {
            Step::Queued | Step::Dataset(_) => 1,
            Step::Transcribe(_) => 2,
            Step::Install(_) => 3,
            Step::Train(_) => 4,
            Step::Ready | Step::Failed(_) | Step::Cancelled => 4,
        }
    }

    /// The job the step waits on.
    pub fn job(&self) -> Option<u64> {
        match self {
            Step::Transcribe(j) => Some(*j),
            Step::Dataset(j) | Step::Install(j) | Step::Train(j) => *j,
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Step::Queued => "queued",
            Step::Dataset(_) => "dataset",
            Step::Transcribe(_) => "transcribe",
            Step::Install(_) => "install",
            Step::Train(_) => "train",
            Step::Ready => "ready",
            Step::Failed(_) => "failed",
            Step::Cancelled => "cancelled",
        }
    }

    pub fn running(&self) -> bool {
        !matches!(self, Step::Ready | Step::Failed(_) | Step::Cancelled)
    }
}

/// One character's setup chain.
#[derive(Clone, Debug)]
pub struct Setup {
    pub character: String,
    pub step: Step,
    /// Fine-tune after the dataset (a backend that cannot ignores it).
    pub train: bool,
    pub min_minutes: Option<f64>,
    started: Instant,
    /// The step (1 to 4) the chain last ran: where a stop happened.
    pub reached: usize,
    /// When each step began; `None` for one passed over (done before).
    pub began: [Option<Instant>; 4],
    /// When the chain stopped (ready, failed or cancelled).
    pub ended: Option<Instant>,
    /// A step started a job: the chain did work, so its end says a first
    /// line in the new voice ([`Setup::sample`]).
    pub worked: bool,
    /// That first line, said once the chain is ready.
    pub sample: Option<Take>,
    /// The fine-tune's record when this chain trained.
    pub trained: Option<Value>,
}

impl Setup {
    fn new(character: &str, train: bool, min_minutes: Option<f64>) -> Setup {
        Setup {
            character: character.to_owned(),
            step: Step::Queued,
            train,
            min_minutes,
            started: Instant::now(),
            reached: 1,
            began: [None; 4],
            ended: None,
            worked: false,
            sample: None,
            trained: None,
        }
    }

    /// When the chain started.
    pub fn started(&self) -> Instant {
        self.started
    }
}

/// A voice as the New line picker lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceState {
    pub id: &'static str,
    pub name: &'static str,
    /// `not trained`, `training` or `ready`.
    pub state: &'static str,
    /// The words under the name: the step in progress, or what is missing.
    pub detail: String,
    pub minutes: f64,
    pub tuned: bool,
    /// The dataset is built: the voice can say a line without a fine-tune.
    pub dataset: bool,
}

// ---------- drafts ----------

/// One of the takes of a draft.
#[derive(Clone, Debug)]
pub struct Take {
    /// 1 to [`TAKES`].
    pub n: usize,
    /// The text said (the draft's text when it was asked).
    pub text: String,
    pub state: RowState,
    pub said: Option<Said>,
    /// The dataset clip whose delivery it copies.
    pub reference: Option<String>,
    pub speed: f32,
    fresh: bool,
}

/// A line kept into a package.
#[derive(Clone, Debug)]
pub struct Kept {
    pub take: usize,
    pub tag: String,
    pub package: String,
    pub file: String,
    pub subtitle: String,
}

/// One new line.
pub struct Draft {
    pub id: u64,
    /// The game sound it was started from (its folder places the new tag).
    pub from_tag: Option<String>,
    pub character: Option<String>,
    /// The scene, as the user wrote it: what the Chat is told.
    pub context: String,
    pub text: String,
    pub variants: Vec<String>,
    pub ask: Option<Arc<Mutex<Asked>>>,
    pub takes: Vec<Take>,
    pub kept: Vec<Kept>,
}

impl Draft {
    pub fn asked(&self) -> Option<Asked> {
        self.ask.as_ref().map(|a| a.lock().expect("ask").clone())
    }

    pub fn take(&self, n: usize) -> Option<&Take> {
        self.takes.iter().find(|t| t.n == n)
    }

    /// A take is queued or being said.
    pub fn busy(&self) -> bool {
        self.takes
            .iter()
            .any(|t| matches!(t.state, RowState::Queued | RowState::Running))
    }
}

/// The new-lines state of the [`App`].
pub struct NewLines {
    pub drafts: Vec<Draft>,
    next_id: u64,
    pub setups: Vec<Setup>,
    sender: Arc<dyn ChatSend>,
    /// The draft the sound editor's pane shows, per game sound.
    pub open: Option<u64>,
}

impl Default for NewLines {
    fn default() -> Self {
        NewLines {
            drafts: Vec::new(),
            next_id: 0,
            setups: Vec::new(),
            sender: Arc::new(RushSend),
            open: None,
        }
    }
}

impl NewLines {
    pub fn set_sender(&mut self, s: Arc<dyn ChatSend>) {
        self.sender = s;
    }

    pub fn draft(&self, id: u64) -> Option<&Draft> {
        self.drafts.iter().find(|d| d.id == id)
    }

    pub fn draft_mut(&mut self, id: u64) -> Option<&mut Draft> {
        self.drafts.iter_mut().find(|d| d.id == id)
    }

    pub fn setup(&self, character: &str) -> Option<&Setup> {
        self.setups.iter().find(|s| s.character == character)
    }
}

/// A tag name made of a line's first words: `hold_on_chief`.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for w in text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(5)
    {
        if !out.is_empty() {
            out.push('_');
        }
        out.push_str(&w.to_ascii_lowercase());
    }
    out.chars().take(32).collect::<String>().trim_end_matches('_').to_owned()
}

/// The tag a kept line is added as: beside the sound it started from (or
/// under `sound\dialog\<character>`), named `<character>_new_<words>_<4
/// hex of the text>`. The same text always gets the same tag.
pub fn new_tag(from: Option<&str>, character: &str, text: &str) -> String {
    let dir = match from.and_then(|t| t.rsplit_once('\\')) {
        Some((d, _)) if !d.is_empty() => d.to_owned(),
        _ => format!("sound\\dialog\\{character}"),
    };
    let hash = content_hash::Sha256::of(text.trim().as_bytes()).to_string();
    let words = slug(text);
    format!(
        "{dir}\\{character}_new_{}{}",
        if words.is_empty() { String::new() } else { format!("{words}_") },
        &hash[..4]
    )
}

/// The text of a CSV: one draft per row. `text`, or `text,tag`, or
/// `character,text[,tag]` when the first column names a character. A
/// header row (`text` in a column) is skipped; fields may be quoted with
/// `"` (`""` is a quote); a blank line is skipped.
pub fn parse_csv(csv: &str) -> Result<Vec<(Option<String>, String, Option<String>)>, String> {
    let mut rows = Vec::new();
    for (n, line) in csv.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields = csv_fields(line).map_err(|e| format!("line {}: {e}", n + 1))?;
        if fields.iter().any(|f| f.trim().eq_ignore_ascii_case("text")) && rows.is_empty() && n == 0 {
            continue;
        }
        let char_of = |f: &str| dataset::character(f.trim()).map(|c| c.id.to_owned());
        let row = match fields.as_slice() {
            [t] => (None, t.clone(), None),
            [a, b] if char_of(a).is_some() => (char_of(a), b.clone(), None),
            [a, b] => (None, a.clone(), Some(b.clone()).filter(|t| !t.trim().is_empty())),
            [a, b, c, ..] => (
                char_of(a),
                b.clone(),
                Some(c.clone()).filter(|t| !t.trim().is_empty()),
            ),
            [] => continue,
        };
        if row.1.trim().is_empty() {
            return Err(format!("line {}: no text", n + 1));
        }
        rows.push((row.0, row.1.trim().to_owned(), row.2.map(|t| t.trim().to_owned())));
    }
    Ok(rows)
}

fn csv_fields(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                chars.next();
                cur.push('"');
            }
            ('"', true) => quoted = false,
            ('"', false) if cur.is_empty() => quoted = true,
            (',', false) => out.push(std::mem::take(&mut cur)),
            (c, _) => cur.push(c),
        }
    }
    if quoted {
        return Err("a quote is not closed".into());
    }
    out.push(cur);
    Ok(out)
}

/// The prompt the Chat gets for a draft.
pub fn chat_prompt(d: &Draft, name: &str, count: usize) -> String {
    let scene = if d.context.trim().is_empty() {
        "(none given: ask the user, or keep the lines general)".to_owned()
    } else {
        d.context.trim().to_owned()
    };
    format!(
        "Studio asks for {count} different new lines of dialogue for {name} (voice id {id}), \
         for the new-line draft {draft}.\n\
         Scene: {scene}\n\
         {place}\
         Each line is one or two short spoken sentences in {name}'s own manner, at most 200 \
         characters, with no stage directions and no speaker name. Make them differ in \
         wording, not just in order.\n\
         Answer by calling the Studio socket: voice.newline.offer {{\"draft\": {draft}, \
         \"lines\": [\"...\", ...]}}. Do not generate audio yourself; Studio does that on \
         this Mac.",
        id = d.character.as_deref().unwrap_or(""),
        draft = d.id,
        place = d
            .from_tag
            .as_deref()
            .map(|t| format!("It sits beside the game sound {t}.\n"))
            .unwrap_or_default(),
    )
}

/// Up to [`TAKES`] distinct reference lines of a dataset: the clone's own
/// pick first, then the nearest others by length.
pub fn references(lines: &[Line]) -> Vec<String> {
    let mut best: Vec<&Line> = lines
        .iter()
        .filter(|l| l.usable() && (3_000..=10_000).contains(&l.duration_ms))
        .collect();
    best.sort_by_key(|l| {
        (
            l.text_from != dataset::TextFrom::Subtitle,
            l.duration_ms.abs_diff(7_000),
            l.id.clone(),
        )
    });
    let mut out: Vec<String> = best.iter().take(TAKES).map(|l| l.id.clone()).collect();
    if out.is_empty()
        && let Ok(l) = dataset::pick_reference(lines, None)
    {
        out.push(l.id.clone());
    }
    out
}

fn character_name(id: &str) -> Option<&'static str> {
    CHARACTERS.iter().find(|c| c.id == id).map(|c| c.name)
}

impl App {
    // ---- the voices ----

    /// What each character's voice is: `not trained`, `training` or
    /// `ready`, with the step it is at.
    pub fn new_line_voices(&self) -> Vec<VoiceState> {
        CHARACTERS.iter().map(|c| self.new_line_voice(c.id).expect("a character")).collect()
    }

    pub fn new_line_voice(&self, id: &str) -> Option<VoiceState> {
        let c = CHARACTERS.iter().find(|c| c.id == id)?;
        let s = self.voice_status(c.id)?;
        let setup = self.voices.new_lines.setup(c.id).filter(|s| s.step.running());
        let backend = self.voices.backend();
        let ready = s.built && (s.tuned || !backend.trains());
        let (state, detail) = if let Some(su) = setup {
            ("training", self.setup_line(su))
        } else if ready {
            ("ready", s.label())
        } else if s.built {
            (
                "not trained",
                format!("{}: not fine-tuned yet", s.label()),
            )
        } else {
            ("not trained", "no dataset yet: it is built from your disc".to_owned())
        };
        Some(VoiceState {
            id: c.id,
            name: c.name,
            state,
            detail,
            minutes: s.minutes,
            tuned: s.tuned,
            dataset: s.built,
        })
    }

    /// The progress line of a running setup: `Step 4 of 4: fine-tuning
    /// 120 of 2000`.
    pub fn setup_line(&self, s: &Setup) -> String {
        let job = s.step.job().and_then(|j| self.voice_job(j));
        let what = match &s.step {
            Step::Ready => "ready".to_owned(),
            Step::Failed(w) => format!("stopped: {}", crate::voice::readable(w)),
            Step::Cancelled => "cancelled".to_owned(),
            running => STEPS[running.number() - 1].1.to_owned(),
        };
        let progress = job
            .as_ref()
            .filter(|j| j["total"].as_u64().unwrap_or(0) > 0)
            .map(|j| format!(" {} of {}", j["done"], j["total"]))
            .unwrap_or_default();
        format!("Step {} of 4: {what}{progress}", s.step.number())
    }

    /// Starts `character`'s setup chain (or says it is running or done).
    /// With `train` false the chain stops after the dataset and the model.
    pub fn new_line_setup(
        &mut self,
        character: &str,
        train: bool,
        min_minutes: Option<f64>,
    ) -> Result<(), VoiceError> {
        dataset::check_id(character)?;
        if character_name(character).is_none() {
            return Err(VoiceError::Invalid(format!(
                "{character:?} is no game character: voice.characters lists them"
            )));
        }
        let nl = &mut self.voices.new_lines;
        if let Some(s) = nl.setups.iter_mut().find(|s| s.character == character) {
            if s.step.running() {
                return Ok(());
            }
            *s = Setup::new(character, train, min_minutes);
            return Ok(());
        }
        nl.setups.push(Setup::new(character, train, min_minutes));
        Ok(())
    }

    /// Cancels `character`'s running setup: its transcription or
    /// fine-tune job is stopped (a fine-tune at once), and the chain ends
    /// as `cancelled`. An install of the shared model runs on to its end.
    /// True when there was a running setup.
    pub fn new_line_cancel(&mut self, character: &str) -> bool {
        let Some(i) = self.voices.new_lines.setups.iter().position(|s| s.character == character && s.step.running())
        else {
            return false;
        };
        if let Some(j) = self.voices.new_lines.setups[i].step.job() {
            self.voices.cancel_job(j);
        }
        let s = &mut self.voices.new_lines.setups[i];
        s.reached = s.step.number();
        s.step = Step::Cancelled;
        s.ended = Some(Instant::now());
        true
    }

    /// Moves every running setup on by one step, and every take and
    /// first line. True while there is more to do.
    pub fn poll_new_lines(&mut self) -> bool {
        let mut active = false;
        for i in 0..self.voices.new_lines.setups.len() {
            if self.voices.new_lines.setups[i].step.running() {
                let was = self.voices.new_lines.setups[i].step.clone();
                self.advance_setup(i);
                self.mark_setup(i, &was);
                active |= self.voices.new_lines.setups[i].step.running();
            }
        }
        let samples = self.poll_samples();
        active | samples | self.poll_takes()
    }

    /// What the training view reads of a step that just ran: when each
    /// step began, where the chain stopped, the fine-tune's record, and
    /// the first line queued once a chain that did work is ready.
    fn mark_setup(&mut self, i: usize, was: &Step) {
        let now = Instant::now();
        let trained = match (was, &self.voices.new_lines.setups[i].step) {
            (Step::Train(Some(j)), Step::Ready) => self.voice_job(*j).map(|v| v["result"].clone()),
            _ => None,
        };
        let s = &mut self.voices.new_lines.setups[i];
        if s.step.job().is_some() {
            s.worked = true;
        }
        if trained.is_some() {
            s.trained = trained;
        }
        if s.step.running() {
            let n = s.step.number();
            s.reached = n;
            if s.began[n - 1].is_none() {
                s.began[n - 1] = Some(now);
            }
            return;
        }
        s.reached = was.number();
        s.ended = Some(now);
        if s.step == Step::Ready && s.worked && s.sample.is_none() {
            let c = s.character.clone();
            let sample = self.sample_take(&c);
            self.voices.new_lines.setups[i].sample = sample;
        }
    }

    /// The first line a new voice says: another of its own lines' text,
    /// from the clone's reference clip, so it is heard at once in the
    /// voice just made.
    fn sample_take(&self, character: &str) -> Option<Take> {
        let lines = dataset::read_manifest(&self.voices_dir().join(character).join(dataset::MANIFEST)).ok()?;
        let refs = references(&lines);
        let reference = refs.first()?.clone();
        let say = refs.get(1).unwrap_or(&reference);
        let text = lines.iter().find(|l| &l.id == say)?.text.clone()?;
        Some(Take {
            n: 1,
            text,
            state: RowState::Queued,
            said: None,
            reference: Some(reference),
            speed: 1.0,
            fresh: false,
        })
    }

    /// One first line per call, as the takes are said. True while one is
    /// left.
    fn poll_samples(&mut self) -> bool {
        let setups = &self.voices.new_lines.setups;
        let Some(i) = setups
            .iter()
            .position(|s| s.sample.as_ref().is_some_and(|t| matches!(t.state, RowState::Queued | RowState::Running)))
        else {
            return false;
        };
        let t = setups[i].sample.as_ref().expect("a sample");
        if t.state == RowState::Queued {
            self.voices.new_lines.setups[i].sample.as_mut().expect("a sample").state = RowState::Running;
            return true;
        }
        let params = SayParams {
            text: t.text.clone(),
            voice: Some(setups[i].character.clone()),
            engine: Engine::Clone,
            play: false,
            reference: t.reference.clone(),
            ..SayParams::default()
        };
        let said = self.voice_say(params);
        let t = self.voices.new_lines.setups[i].sample.as_mut().expect("a sample");
        match said {
            Ok(s) => {
                t.said = Some(s);
                t.state = RowState::Done;
            }
            Err(e) => t.state = RowState::Failed(e.to_string()),
        }
        self.voices
            .new_lines
            .setups
            .iter()
            .any(|s| s.sample.as_ref().is_some_and(|t| matches!(t.state, RowState::Queued | RowState::Running)))
    }

    /// Plays `character`'s first line.
    pub fn new_line_sample_play(&mut self, character: &str) -> Result<(), String> {
        let s = self
            .voices
            .new_lines
            .setup(character)
            .and_then(|s| s.sample.as_ref())
            .and_then(|t| t.said.clone())
            .ok_or_else(|| format!("{character}'s first line has not been said"))?;
        let clip = super::audition::Clip {
            rate: s.levels.rate,
            channels: 1,
            pcm: s.pcm.clone(),
        };
        self.sound_play_clip(&clip).map(|_| ()).map_err(|e| e.to_string())
    }

    /// Runs the chains and the takes to their end, now (jobs run on their
    /// own threads: this waits for them). `limit` bounds the wait.
    pub fn new_line_run(&mut self, limit: std::time::Duration) {
        let until = Instant::now() + limit;
        while self.poll_new_lines() && Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    fn advance_setup(&mut self, i: usize) {
        let (character, step, train, min) = {
            let s = &self.voices.new_lines.setups[i];
            (s.character.clone(), s.step.clone(), s.train, s.min_minutes)
        };
        let set = |app: &mut App, step: Step| app.voices.new_lines.setups[i].step = step;
        let fail = |app: &mut App, e: VoiceError| set(app, Step::Failed(e.to_string()));
        // A job's end: Some(Ok) done, Some(Err) failed, None running.
        let ended = |app: &App, id: u64| -> Option<Result<(), String>> {
            let j = app.voice_job(id)?;
            match j["state"].as_str() {
                Some("running") => None,
                Some("done") => Some(Ok(())),
                _ => Some(Err(j["why"].as_str().unwrap_or("the job failed").to_owned())),
            }
        };
        match step {
            Step::Queued => set(self, Step::Dataset(None)),
            Step::Dataset(Some(job)) => match ended(self, job) {
                None => {}
                Some(Err(why)) => set(self, Step::Failed(why)),
                // Built: the clips with no subtitle are transcribed next.
                Some(Ok(())) => match self.start_asr_if_pending(&character) {
                    Ok(Some(job)) => set(self, Step::Transcribe(job)),
                    Ok(None) => set(self, Step::Install(None)),
                    Err(e) => fail(self, e),
                },
            },
            Step::Dataset(None) => {
                if self.voices.is_busy() {
                    return;
                }
                let dir = self.voices_dir().join(&character);
                let lines = dataset::read_manifest(&dir.join(dataset::MANIFEST)).ok();
                let summary = lines.as_deref().map(dataset::summarize);
                match summary {
                    Some(s) if s.usable > 0 && s.pending_asr == 0 => set(self, Step::Install(None)),
                    Some(s) if s.pending_asr > 0 => match self.start_asr(&character) {
                        Ok(job) => set(self, Step::Transcribe(job)),
                        Err(e) => fail(self, e),
                    },
                    _ => match self.start_dataset(&character) {
                        Ok(Some(job)) => set(self, Step::Dataset(Some(job))),
                        Err(e) => fail(self, e),
                        // No source to read on a worker (a lone open
                        // scenario): read it here.
                        Ok(None) => {
                            let r = self.voice_dataset_build(super::voices::BuildParams {
                                character: character.clone(),
                                asr: true,
                                ..Default::default()
                            });
                            match r {
                                Ok(v) => match v["asr_job"].as_u64() {
                                    Some(job) => set(self, Step::Transcribe(job)),
                                    None => set(self, Step::Install(None)),
                                },
                                Err(e) => fail(self, e),
                            }
                        }
                    },
                }
            }
            Step::Transcribe(job) => match ended(self, job) {
                None => {}
                Some(Ok(())) => set(self, Step::Install(None)),
                Some(Err(why)) => set(self, Step::Failed(why)),
            },
            Step::Install(job) => {
                if let Some(j) = job {
                    match ended(self, j) {
                        None => return,
                        Some(Err(why)) => return set(self, Step::Failed(why)),
                        Some(Ok(())) => {}
                    }
                }
                match self.voices.start_install() {
                    Ok(None) => set(self, Step::Train(None)),
                    Ok(Some(j)) => set(self, Step::Install(Some(j))),
                    Err(e) => fail(self, e),
                }
            }
            Step::Train(job) => {
                if let Some(j) = job {
                    return match ended(self, j) {
                        None => {}
                        Some(Ok(())) => set(self, Step::Ready),
                        Some(Err(why)) => set(self, Step::Failed(why)),
                    };
                }
                let backend = self.voices.backend();
                self.voices.clone.voices_dir = self.voices_dir();
                if !train
                    || !backend.trains()
                    || self.voices.clone.trained(&character).is_some()
                {
                    return set(self, Step::Ready);
                }
                if self.voices.is_busy() {
                    return;
                }
                match self.voice_clone_train(&character, None, min) {
                    Ok(v) => set(self, Step::Train(v["job"].as_u64())),
                    Err(e) => fail(self, e),
                }
            }
            Step::Ready | Step::Failed(_) | Step::Cancelled => {}
        }
    }

    // ---- drafts ----

    /// Starts a new line: from a game sound (its voice is the character
    /// its path maps to), or from a character. The draft's id.
    pub fn new_line_start(
        &mut self,
        tag: Option<&str>,
        character: Option<&str>,
        context: &str,
        text: &str,
    ) -> Result<u64, VoiceError> {
        if let Some(c) = character {
            if character_name(c).is_none() {
                return Err(VoiceError::Invalid(format!(
                    "character {c:?}: voice.newline.voices lists the characters"
                )));
            }
        }
        let character = character
            .map(str::to_owned)
            .or_else(|| tag.and_then(super::links::voice_of).map(str::to_owned));
        let nl = &mut self.voices.new_lines;
        nl.next_id += 1;
        let id = nl.next_id;
        nl.drafts.push(Draft {
            id,
            from_tag: tag.map(str::to_owned),
            character,
            context: context.trim().to_owned(),
            text: text.trim().to_owned(),
            variants: Vec::new(),
            ask: None,
            takes: Vec::new(),
            kept: Vec::new(),
        });
        nl.open = Some(id);
        Ok(id)
    }

    /// The draft `id`, or why not.
    fn draft_of(&mut self, id: u64) -> Result<&mut Draft, VoiceError> {
        self.voices
            .new_lines
            .draft_mut(id)
            .ok_or_else(|| VoiceError::Invalid(format!("no new line {id}: voice.newline.start makes one")))
    }

    pub fn new_line_set_character(&mut self, id: u64, character: &str) -> Result<(), VoiceError> {
        if character_name(character).is_none() {
            return Err(VoiceError::Invalid(format!("{character:?} is no game character")));
        }
        let d = self.draft_of(id)?;
        if d.busy() {
            return Err(VoiceError::Busy("its takes are being said".into()));
        }
        d.character = Some(character.to_owned());
        d.takes.clear();
        d.variants.clear();
        Ok(())
    }

    pub fn new_line_remove(&mut self, id: u64) {
        let nl = &mut self.voices.new_lines;
        nl.drafts.retain(|d| d.id != id);
        if nl.open == Some(id) {
            nl.open = None;
        }
    }

    /// Asks the Chat for `count` variants. The answer comes back as
    /// [`App::new_line_offer`].
    pub fn new_line_write(&mut self, id: u64, count: usize, context: Option<&str>) -> Result<String, VoiceError> {
        let session = self.chat_session().map(str::to_owned).ok_or_else(|| {
            VoiceError::Setup(
                "the Chat has no session yet: open View > Chat and sign in to Rush first, or write the line yourself".into(),
            )
        })?;
        let sender = self.voices.new_lines.sender.clone();
        let d = self.draft_of(id)?;
        let Some(c) = d.character.clone() else {
            return Err(VoiceError::Invalid("pick the character first".into()));
        };
        if let Some(ctx) = context {
            d.context = ctx.trim().to_owned();
        }
        if d.context.is_empty() {
            return Err(VoiceError::Invalid(
                "context: say what is happening in the scene, so the lines fit it".into(),
            ));
        }
        let prompt = chat_prompt(d, character_name(&c).unwrap_or(&c), count.clamp(1, MAX_VARIANTS));
        let state = Arc::new(Mutex::new(Asked::Sending));
        d.ask = Some(state.clone());
        let text = prompt.clone();
        std::thread::spawn(move || {
            let r = sender.send(&session, &text);
            *state.lock().expect("ask") = match r {
                Ok(()) => Asked::Sent,
                Err(e) => Asked::Failed(e),
            };
        });
        Ok(prompt)
    }

    /// Takes the variants (the Chat's answer, or an agent's own) as the
    /// draft's. Empty and over-long lines are refused whole.
    pub fn new_line_offer(&mut self, id: u64, lines: &[String]) -> Result<usize, VoiceError> {
        let mut out = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            let l = l.trim();
            if l.is_empty() {
                return Err(VoiceError::Invalid(format!("lines[{i}]: empty")));
            }
            if l.chars().count() > MAX_TEXT {
                return Err(VoiceError::Invalid(format!("lines[{i}]: over {MAX_TEXT} characters")));
            }
            if !out.iter().any(|x| x == l) {
                out.push(l.to_owned());
            }
        }
        if out.is_empty() || out.len() > MAX_VARIANTS {
            return Err(VoiceError::Invalid(format!("lines: 1 to {MAX_VARIANTS} lines")));
        }
        let d = self.draft_of(id)?;
        d.variants = out;
        if d.text.is_empty() {
            d.text = d.variants[0].clone();
        }
        Ok(d.variants.len())
    }

    /// Picks variant `n` (1 based) as the text.
    pub fn new_line_pick(&mut self, id: u64, n: usize) -> Result<String, VoiceError> {
        let d = self.draft_of(id)?;
        let v = d
            .variants
            .get(n.wrapping_sub(1))
            .cloned()
            .ok_or_else(|| VoiceError::Invalid(format!("variant {n}: there are {}", d.variants.len())))?;
        d.text = v.clone();
        Ok(v)
    }

    /// Queues [`TAKES`] takes of `text` (or the draft's text) in the
    /// draft's voice. The takes are said one per [`App::poll_new_lines`].
    pub fn new_line_generate(&mut self, id: u64, text: Option<&str>, takes: usize) -> Result<usize, VoiceError> {
        let (character, text) = {
            let d = self.draft_of(id)?;
            if d.busy() {
                return Err(VoiceError::Busy("its takes are being said".into()));
            }
            if let Some(t) = text {
                d.text = t.trim().to_owned();
            }
            let Some(c) = d.character.clone() else {
                return Err(VoiceError::Invalid("pick the character first".into()));
            };
            if d.text.is_empty() {
                return Err(VoiceError::Invalid("text: type the line, or write it with the Chat".into()));
            }
            if d.text.chars().count() > MAX_TEXT {
                return Err(VoiceError::Invalid(format!("text: over {MAX_TEXT} characters")));
            }
            (c, d.text.clone())
        };
        let v = self
            .voice_status(&character)
            .ok_or_else(|| VoiceError::Invalid(format!("no voice {character}")))?;
        if !v.built {
            return Err(VoiceError::Setup(format!(
                "{} is not set up: voice.newline.setup builds the voice from your disc first",
                v.name
            )));
        }
        let refs = dataset::read_manifest(&self.voices_dir().join(&character).join(dataset::MANIFEST))
            .map(|l| references(&l))
            .unwrap_or_default();
        let n = takes.clamp(1, TAKES);
        let d = self.draft_of(id)?;
        d.takes = (0..n)
            .map(|i| Take {
                n: i + 1,
                text: text.clone(),
                state: RowState::Queued,
                said: None,
                reference: (!refs.is_empty()).then(|| refs[i % refs.len()].clone()),
                speed: SPEEDS[i],
                fresh: false,
            })
            .collect();
        Ok(n)
    }

    /// Asks take `n` again, instead of the cache.
    pub fn new_line_retake(&mut self, id: u64, n: usize) -> Result<(), VoiceError> {
        let d = self.draft_of(id)?;
        let t = d
            .takes
            .iter_mut()
            .find(|t| t.n == n)
            .ok_or_else(|| VoiceError::Invalid(format!("take {n}: not made yet")))?;
        if matches!(t.state, RowState::Queued | RowState::Running) {
            return Err(VoiceError::Busy("it is being said".into()));
        }
        t.fresh = true;
        t.state = RowState::Queued;
        t.said = None;
        Ok(())
    }

    /// One take per call: a running one is said, else the next queued one
    /// starts. True while takes are left.
    fn poll_takes(&mut self) -> bool {
        let found = self.voices.new_lines.drafts.iter().enumerate().find_map(|(i, d)| {
            d.takes
                .iter()
                .position(|t| t.state == RowState::Running)
                .map(|j| (i, j))
        });
        if let Some((i, j)) = found {
            let d = &self.voices.new_lines.drafts[i];
            let t = &d.takes[j];
            let params = SayParams {
                text: t.text.clone(),
                voice: d.character.clone(),
                engine: Engine::Clone,
                play: false,
                fresh: t.fresh,
                reference: t.reference.clone(),
                speed: (t.speed != 1.0).then_some(t.speed),
                ..SayParams::default()
            };
            let said = self.voice_say(params);
            let t = &mut self.voices.new_lines.drafts[i].takes[j];
            t.fresh = false;
            match said {
                Ok(s) => {
                    t.said = Some(s);
                    t.state = RowState::Done;
                }
                Err(e) => t.state = RowState::Failed(e.to_string()),
            }
        } else {
            for d in &mut self.voices.new_lines.drafts {
                if let Some(t) = d.takes.iter_mut().find(|t| t.state == RowState::Queued) {
                    t.state = RowState::Running;
                    break;
                }
            }
        }
        self.voices.new_lines.drafts.iter().any(Draft::busy)
    }

    /// Plays take `n`.
    pub fn new_line_play(&mut self, id: u64, n: usize) -> Result<(), String> {
        let s = self
            .voices
            .new_lines
            .draft(id)
            .and_then(|d| d.take(n))
            .and_then(|t| t.said.clone())
            .ok_or_else(|| format!("take {n} has not been said"))?;
        let clip = super::audition::Clip {
            rate: s.levels.rate,
            channels: 1,
            pcm: s.pcm.clone(),
        };
        self.sound_play_clip(&clip).map(|_| ()).map_err(|e| e.to_string())
    }

    /// Keeps take `n` as a sound of `package` (default the edit target): a
    /// `sound` item with the new tag, and the line's subtitle in the
    /// package's [`RECORD`].
    pub fn new_line_keep(
        &mut self,
        id: u64,
        n: usize,
        subtitle: Option<&str>,
        tag: Option<&str>,
        package: Option<&str>,
    ) -> Result<Kept, String> {
        let target = package
            .map(str::to_owned)
            .or_else(|| self.edit_target())
            .ok_or_else(|| super::edit_target::NO_TARGET.to_owned())?;
        let (character, from, take) = {
            let d = self.voices.new_lines.draft(id).ok_or_else(|| format!("no new line {id}"))?;
            let t = d.take(n).ok_or_else(|| format!("take {n} is not made yet"))?;
            if t.state != RowState::Done || t.said.is_none() {
                return Err(format!("take {n} has not been said (it is {})", t.state.name()));
            }
            (d.character.clone().unwrap_or_default(), d.from_tag.clone(), t.clone())
        };
        let said = take.said.as_ref().expect("said");
        let subtitle = subtitle.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(take.text.trim()).to_owned();
        let tag = match tag.map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => t.replace('/', "\\"),
            None => new_tag(from.as_deref(), &character, &take.text),
        };
        let path = self.save_voice_item(&target, &said.file, "", Some(&tag))?;
        self.record_subtitle(&target, &tag, &character, &take.text, &subtitle, from.as_deref())
            .map_err(|e| {
                format!(
                    "the sound was kept ({}) but its subtitle was not recorded: {e}",
                    path.display()
                )
            })?;
        let kept = Kept {
            take: n,
            tag,
            package: target,
            file: path.display().to_string(),
            subtitle,
        };
        if let Some(d) = self.voices.new_lines.draft_mut(id) {
            d.kept.retain(|k| k.tag != kept.tag);
            d.kept.push(kept.clone());
        }
        Ok(kept)
    }

    /// Writes (or updates) the line's entry in the package's subtitle
    /// record, a `data` item.
    fn record_subtitle(
        &self,
        package: &str,
        tag: &str,
        character: &str,
        text: &str,
        subtitle: &str,
        from: Option<&str>,
    ) -> Result<(), String> {
        use super::package_doc as doc;
        let data = self.data_root();
        let old = doc::item_file(&data, package, content::package::Kind::Data, RECORD)
            .map_err(|e| e.to_string())?;
        let mut v: Value = match old {
            Some(t) => serde_json::from_str(&t).map_err(|e| format!("{RECORD}: {e}"))?,
            None => json!({"lines": []}),
        };
        let lines = v["lines"]
            .as_array_mut()
            .ok_or_else(|| format!("{RECORD}: no \"lines\" list"))?;
        let entry = json!({
            "tag": tag,
            "character": character,
            "text": text,
            "subtitle": subtitle,
            "beside": from,
        });
        match lines.iter_mut().find(|l| {
            l["tag"].as_str().is_some_and(|t| t.eq_ignore_ascii_case(tag))
        }) {
            Some(l) => *l = entry,
            None => lines.push(entry),
        }
        let text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())? + "\n";
        doc::put_item_file(
            &data,
            package,
            content::package::Kind::Data,
            RECORD,
            content::package::Maps::default(),
            &text,
        )
        .map(drop)
        .map_err(|e| e.to_string())
    }

    /// Draft `id`'s json.
    pub fn new_line_json(&self, id: u64, wave: usize) -> Option<Value> {
        let d = self.voices.new_lines.draft(id)?;
        let voice = d.character.as_deref().and_then(|c| self.new_line_voice(c));
        let takes: Vec<Value> = d
            .takes
            .iter()
            .map(|t| {
                let mut v = json!({
                    "take": t.n,
                    "text": t.text,
                    "state": t.state.name(),
                    "reference": t.reference,
                    "speed": t.speed,
                });
                if let Some(w) = t.state.why() {
                    v["why"] = json!(w);
                }
                if let Some(s) = &t.said {
                    v["file"] = json!(s.file.display().to_string());
                    v["cached"] = json!(s.cached);
                    v["duration_ms"] = json!(s.levels.duration_ms);
                    v["levels"] = json!({"lufs": s.levels.lufs, "peak_dbfs": s.levels.peak_dbfs});
                    v["verdict"] = json!({"level": s.verdict.level, "text": s.verdict.text});
                    if wave > 0 {
                        let clip = super::audition::Clip {
                            rate: s.levels.rate,
                            channels: 1,
                            pcm: s.pcm.clone(),
                        };
                        v["waveform"] = json!(
                            clip.peaks(wave)
                                .iter()
                                .map(|[lo, hi]| [
                                    (f64::from(*lo) / 32768.0 * 100.0).round() / 100.0,
                                    (f64::from(*hi) / 32768.0 * 100.0).round() / 100.0,
                                ])
                                .collect::<Vec<_>>()
                        );
                    }
                }
                v
            })
            .collect();
        let ask = d.asked().map(|a| match a {
            Asked::Sending => json!({"state": "sending"}),
            Asked::Sent => json!({"state": "sent"}),
            Asked::Failed(w) => json!({"state": "failed", "why": w}),
        });
        Some(json!({
            "draft": d.id,
            "tag": d.from_tag,
            "character": d.character,
            "voice": voice.map(|v| json!({
                "id": v.id, "name": v.name, "state": v.state, "detail": v.detail,
                "minutes": v.minutes, "tuned": v.tuned, "dataset": v.dataset,
            })),
            "context": d.context,
            "text": d.text,
            "variants": d.variants,
            "ask": ask,
            "takes": takes,
            "busy": d.busy(),
            "kept": d.kept.iter().map(|k| json!({
                "take": k.take, "tag": k.tag, "package": k.package,
                "file": k.file, "subtitle": k.subtitle,
            })).collect::<Vec<_>>(),
        }))
    }

    /// The setup chains, as json.
    pub fn new_line_setups_json(&self) -> Vec<Value> {
        self.voices
            .new_lines
            .setups
            .iter()
            .map(|s| {
                let mut v = json!({
                    "character": s.character,
                    "step": s.step.name(),
                    "number": s.step.number(),
                    "of": 4,
                    "line": self.setup_line(s),
                    "elapsed_ms": s.started.elapsed().as_millis() as u64,
                });
                if let Step::Failed(w) = &s.step {
                    v["why"] = json!(w);
                }
                if !s.step.running() {
                    v["reached"] = json!(s.reached);
                }
                if let Some(t) = &s.sample {
                    let mut sample = json!({
                        "text": t.text,
                        "state": match &t.state {
                            RowState::Idle | RowState::Queued => "queued",
                            RowState::Running => "running",
                            RowState::Done => "done",
                            RowState::Failed(_) => "failed",
                        },
                    });
                    if let RowState::Failed(w) = &t.state {
                        sample["why"] = json!(w);
                    }
                    if let Some(said) = &t.said {
                        sample["file"] = json!(said.file.display().to_string());
                        sample["duration_ms"] = json!(said.levels.duration_ms);
                    }
                    v["sample"] = sample;
                }
                v
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_tag_sits_beside_its_sound_and_is_the_same_each_time() {
        let a = new_tag(Some(r"sound\dialog\levels\test\mission\l01_0010_cor"), "cortana", "Hold on, Chief!");
        assert!(a.starts_with(r"sound\dialog\levels\test\mission\cortana_new_hold_on_chief_"), "{a}");
        assert_eq!(a, new_tag(Some(r"sound\dialog\levels\test\mission\l01_0010_cor"), "cortana", " Hold on, Chief! "));
        assert_ne!(a, new_tag(None, "cortana", "Hold on, Chief?"));
        let b = new_tag(None, "johnson", "Move it.");
        assert!(b.starts_with(r"sound\dialog\johnson\johnson_new_move_it_"), "{b}");
    }

    #[test]
    fn a_csv_gives_lines_with_an_optional_character_and_tag() {
        let rows = parse_csv(
            "text,tag\n\"Hold on, Chief.\",sound\\dialog\\x\\a\n\ncortana,\"He said \"\"go\"\".\",\njohnson,Move it.,sound\\b\nPlain line\n",
        )
        .unwrap();
        assert_eq!(rows.len(), 4, "{rows:?}");
        assert_eq!(rows[0], (None, "Hold on, Chief.".into(), Some(r"sound\dialog\x\a".into())));
        assert_eq!(rows[1], (Some("cortana".into()), "He said \"go\".".into(), None));
        assert_eq!(rows[2].0.as_deref(), Some("johnson"));
        assert_eq!(rows[3], (None, "Plain line".into(), None));
        assert!(parse_csv("\"open").unwrap_err().contains("quote"));
        assert!(parse_csv("cortana,   ").unwrap_err().contains("no text"));
    }
}
