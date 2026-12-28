//! Voices: game characters cloned from the user's own disc. The dataset
//! builder over the source's maps ([`AppLines`], the Tags tool's audition
//! decoder), the clone's install, transcription and training as background
//! jobs over the sidecar, and the state the voice document and the agent
//! API's `voice.characters`, `voice.dataset.*` and `voice.clone.*` share.
//! A voice is a document (`Doc::Voice`), which the Voice screen shows:
//! [`App::open_voice`].
//! Saying a line is `App::voice_say` with `Engine::Clone`
//! (`app::announcer`). docs/apps/studio/voice-cloning.md.
//!
//! Everything is written under `<data root>/voices/<character>/`
//! (datasets, fine-tunes, lines) or the caches dir (the sidecar's model and
//! base weights): never in a checkout, never uploaded.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use map::TagId;
use serde_json::{Value, json};

use super::App;
pub use super::audition::envelope;
use super::shell::Doc;
use crate::voice::clone::{CloneVoice, TRAINED};
use crate::voice::dataset::{
    self, CHARACTERS, Decoded, DialogueSound, LineSource, Options, Rules, TextFrom,
};
use crate::voice::maker::{Lesson, NEEDS_MINUTES};
use crate::voice::sidecar::{Backend, Launcher, Progress};
use crate::voice::{Engine, VoiceError, write_atomic};

/// Clips transcribed per sidecar request.
const ASR_BATCH: usize = 16;

/// The fewest minutes of text-bearing speech a fine-tune starts from.
pub const MIN_TRAIN_MINUTES: f64 = NEEDS_MINUTES;

/// Clips a transcription's feed keeps: the newest.
const FEED_CLIPS: usize = 24;
/// Loss points a fine-tune's feed keeps; past it every other one goes.
const FEED_LOSSES: usize = 512;
/// Bars in a heard clip's envelope.
pub const ENVELOPE: usize = 40;

/// A job's state, shared with its thread.
#[derive(Default)]
struct Shared {
    progress: Progress,
    log: Vec<String>,
    outcome: Option<Result<Value, String>>,
    ended_ms: Option<u64>,
    feed: Feed,
    /// Kills what the job waits on (its sidecar): [`Voices::cancel_job`].
    stop: Option<crate::voice::sidecar::Stopper>,
}

/// What a job reports beside its count, for the steps of Set up
/// (`app::voice_setup`). Each is a real event of the job, stamped when it
/// came.
#[derive(Clone, Debug, Default)]
pub struct Feed {
    /// A transcription's clips as the Whisper wrote them out, newest last.
    pub clips: VecDeque<Heard>,
    /// A fine-tune's loss, `(step, mean loss)`, as the sidecar reports it.
    pub losses: Vec<(u64, f32)>,
    /// The lines one pass of a fine-tune trains on: an epoch's steps.
    pub per_epoch: u64,
    /// The clips a dataset build has kept so far.
    pub found: u64,
    /// The first count of this stage and when it came: the rate's start.
    pub first: Option<(Instant, u64)>,
}

/// One clip a transcription wrote out.
#[derive(Clone, Debug)]
pub struct Heard {
    pub at: Instant,
    /// The clip: its sound's name.
    pub name: String,
    /// What the Whisper heard; `None` when it heard nothing.
    pub text: Option<String>,
    pub duration_ms: u64,
    /// The clip's loudness in [`ENVELOPE`] bars, 0 to 255.
    pub envelope: Vec<u8>,
}

/// A job as the training view reads it.
#[derive(Clone, Debug)]
pub struct JobView {
    pub kind: &'static str,
    /// `running`, `done`, `failed` or `cancelled`.
    pub state: &'static str,
    pub progress: Progress,
    pub feed: Feed,
    pub log: Vec<String>,
    pub started: Instant,
    pub result: Option<Value>,
}

/// The handle a job's thread reports its feed through and asks whether
/// it was cancelled.
#[derive(Clone)]
pub(crate) struct JobCtl {
    shared: Arc<Mutex<Shared>>,
    cancel: Arc<AtomicBool>,
}

impl JobCtl {
    /// Cancel was asked: stop at the next safe point.
    pub(crate) fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn with(&self, f: impl FnOnce(&mut Shared)) {
        if let Ok(mut s) = self.shared.lock() {
            f(&mut s);
        }
    }

    /// A clip was written out.
    pub(crate) fn heard(&self, h: Heard) {
        self.with(|s| {
            s.feed.clips.push_back(h);
            while s.feed.clips.len() > FEED_CLIPS {
                s.feed.clips.pop_front();
            }
        });
    }

    /// The fine-tune's loss at `step`.
    pub(crate) fn loss(&self, step: u64, loss: f32) {
        self.with(|s| {
            let l = &mut s.feed.losses;
            l.push((step, loss));
            if l.len() > FEED_LOSSES {
                let kept: Vec<_> = l.iter().copied().enumerate().filter(|(i, _)| i % 2 == 0).map(|(_, p)| p).collect();
                *l = kept;
            }
        });
    }

    pub(crate) fn per_epoch(&self, lines: u64) {
        self.with(|s| s.feed.per_epoch = lines);
    }

    /// The clips a dataset build has kept so far.
    pub(crate) fn found(&self, clips: u64) {
        self.with(|s| s.feed.found = clips);
    }

    /// What kills the job's sidecar on a cancel. A cancel asked before
    /// this found no stopper to call ([`Voices::cancel_job`]), and the
    /// sidecar outlived the job it was started for: on a busy machine that
    /// was one fine-tune in five. It is called here instead.
    pub(crate) fn stop_with(&self, stop: Option<crate::voice::sidecar::Stopper>) {
        let mut late = None;
        self.with(|s| {
            s.stop = stop;
            if self.cancel.load(Ordering::SeqCst) {
                late = s.stop.take();
            }
        });
        // Outside the lock, as `cancel_job` calls it.
        if let Some(stop) = late {
            stop();
        }
    }
}

/// The mean loss in a fine-tune's progress text (`loss 0.4123`).
pub fn loss_of(p: &Progress) -> Option<f32> {
    let t = p.text.as_deref()?;
    let rest = t.trim().strip_prefix("loss")?;
    rest.trim().split_whitespace().next()?.parse::<f32>().ok().filter(|l| l.is_finite())
}

/// The envelope of the WAV at `path`, or flat when it cannot be read.
fn envelope_of(path: &std::path::Path) -> Vec<u8> {
    std::fs::read(path)
        .ok()
        .and_then(|b| crate::voice::audio::read_wav(&b).ok())
        .map(|p| envelope(&p.samples, ENVELOPE))
        .unwrap_or_else(|| vec![0; ENVELOPE])
}

/// What a job failed with when it was cancelled.
pub const CANCELLED: &str = "cancelled";

/// How far `p` is, 0 to 1 (0 with no total).
pub fn share_of(p: &Progress) -> f32 {
    if p.total == 0 { 0.0 } else { (p.done as f32 / p.total as f32).clamp(0.0, 1.0) }
}

/// A background job: install, transcribe or train.
struct Job {
    id: u64,
    kind: &'static str,
    character: Option<String>,
    backend: Backend,
    started: Instant,
    shared: Arc<Mutex<Shared>>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    fn running(&self) -> bool {
        self.shared
            .lock()
            .map(|s| s.outcome.is_none())
            .unwrap_or(false)
    }

    fn state(&self, s: &Shared) -> &'static str {
        match &s.outcome {
            None => "running",
            Some(Ok(_)) => "done",
            Some(Err(_)) if self.cancel.load(Ordering::SeqCst) => "cancelled",
            Some(Err(_)) => "failed",
        }
    }

    fn json(&self) -> Value {
        let s = self.shared.lock().expect("job state");
        let elapsed = s
            .ended_ms
            .unwrap_or_else(|| self.started.elapsed().as_millis() as u64);
        let mut v = json!({
            "id": self.id,
            "kind": self.kind,
            "character": self.character,
            "backend": self.backend.id(),
            "state": self.state(&s),
            "stage": s.progress.stage,
            "done": s.progress.done,
            "total": s.progress.total,
            "text": s.progress.text,
            "elapsed_ms": elapsed,
            "log": s.log,
        });
        if let Some((step, loss)) = s.feed.losses.last() {
            v["loss"] = json!({"step": step, "mean": loss});
        }
        if s.feed.per_epoch > 0 {
            v["epoch"] = json!(s.progress.done / s.feed.per_epoch + 1);
        }
        match &s.outcome {
            Some(Ok(r)) => v["result"] = r.clone(),
            Some(Err(w)) => v["why"] = json!(w),
            None => {}
        }
        v
    }

    fn view(&self) -> JobView {
        let s = self.shared.lock().expect("job state");
        JobView {
            kind: self.kind,
            state: self.state(&s),
            progress: s.progress.clone(),
            feed: s.feed.clone(),
            log: s.log.iter().rev().take(4).rev().cloned().collect(),
            started: self.started,
            result: match &s.outcome {
                Some(Ok(r)) => Some(r.clone()),
                _ => None,
            },
        }
    }
}

/// The id of the announcer's voice: the Fish Audio voice that says one
/// line at a time, beside the characters' clones.
pub const ANNOUNCER: &str = "announcer";

/// The pane of the voice document in front (docs/apps/studio/studio-flow.md,
/// "Voices and the announcer").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pane {
    /// The dataset, the model, the fine-tune and the jobs' progress.
    Setup,
    /// The lines the voice says.
    #[default]
    Lines,
}

/// What a voice's row says: whether it can say lines yet, and what is
/// left to set up. A character's comes from its directory under
/// `<data root>/voices`; the announcer's has nothing to set up here.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceStatus {
    pub id: String,
    pub name: String,
    /// The dataset is built.
    pub built: bool,
    /// Minutes of speech with text.
    pub minutes: f64,
    /// Clips waiting for a transcript.
    pub pending: usize,
    /// A fine-tune is trained for the picked model.
    pub tuned: bool,
}

impl VoiceStatus {
    /// The announcer (not a clone) has no setup.
    pub fn is_announcer(&self) -> bool {
        self.id == ANNOUNCER
    }

    /// The voice cannot say lines until its Setup is done.
    pub fn needs_setup(&self) -> bool {
        !self.is_announcer() && !self.built
    }

    /// The state in one word: `no dataset`, `dataset`, `fine-tuned` or
    /// `announcer`.
    pub fn state(&self) -> &'static str {
        if self.is_announcer() {
            "announcer"
        } else if !self.built {
            "no dataset"
        } else if self.tuned {
            "fine-tuned"
        } else {
            "dataset"
        }
    }

    /// `12.3 min of speech, fine-tuned`, or why it is not ready.
    pub fn label(&self) -> String {
        if self.is_announcer() {
            return "Fish Audio, one line at a time".into();
        }
        if !self.built {
            return "no dataset yet (Setup)".into();
        }
        format!(
            "{:.1} min of speech{}{}",
            self.minutes,
            if self.tuned { ", fine-tuned" } else { "" },
            if self.pending > 0 {
                format!(", {} lines to transcribe", self.pending)
            } else {
                String::new()
            }
        )
    }
}

/// The Voices state in the [`App`].
pub struct Voices {
    launcher: Arc<dyn Launcher>,
    /// The clone that says lines (`voice_say` with [`Engine::Clone`]).
    pub clone: CloneVoice,
    /// Where the dataset builder reads from instead of the source's maps
    /// (the tests' invented maps).
    pub lines: Option<Arc<Mutex<dyn LineSource + Send>>>,
    jobs: Vec<Job>,
    next_job: u64,
    /// The lines of the batch ([`super::voice_batch`]).
    pub batch: super::voice_batch::Batch,
    /// The voice the voice document shows (`Doc::Voice`): a character id
    /// or [`ANNOUNCER`]. `None` while no voice is open.
    pub doc: Option<String>,
    /// Whether that document shows its lines or its steps.
    pub pane: Pane,
    /// The new lines being made, and the voices' one-time setups.
    pub new_lines: super::new_line::NewLines,
    /// The read-only inventory of the sources (`voice.inventory`).
    pub inventory: super::voice_inventory::Inventories,
    /// The lines the voices made.
    pub made: super::voice_made::MadeLines,
    /// The real lines of the shown level.
    pub level: super::voice_lines::Level,
    /// What the Voice screen shows of a voice.
    pub view: super::voice_lines::View,
    /// How the voices stand, as last looked at.
    pub(super) facts: super::voice_setup::FactsKept,
}

impl Default for Voices {
    fn default() -> Self {
        Voices::with_launcher(default_launcher())
    }
}

#[cfg(not(test))]
fn default_launcher() -> Arc<dyn Launcher> {
    Arc::new(crate::voice::sidecar::Managed::default())
}

/// In a test, never whisper.cpp: the fake sidecar, not installed.
#[cfg(test)]
fn default_launcher() -> Arc<dyn Launcher> {
    Arc::new(crate::voice::fake::FakeLauncher::default())
}

impl Voices {
    pub fn with_launcher(launcher: Arc<dyn Launcher>) -> Voices {
        Voices {
            clone: CloneVoice::new(launcher.clone(), Backend::default(), PathBuf::new()),
            launcher,
            lines: None,
            jobs: Vec::new(),
            next_job: 1,
            batch: Default::default(),
            doc: None,
            pane: Pane::default(),
            new_lines: Default::default(),
            inventory: Default::default(),
            made: Default::default(),
            level: Default::default(),
            view: Default::default(),
            facts: Default::default(),
        }
    }

    /// Uses `launcher` from now on (the tests' fake). The voice in front
    /// stays there; what was known of the voices is looked at again.
    pub fn set_launcher(&mut self, launcher: Arc<dyn Launcher>) {
        let backend = self.clone.backend;
        *self = Voices {
            lines: self.lines.take(),
            jobs: std::mem::take(&mut self.jobs),
            next_job: self.next_job,
            batch: std::mem::take(&mut self.batch),
            new_lines: std::mem::take(&mut self.new_lines),
            inventory: std::mem::take(&mut self.inventory),
            made: std::mem::take(&mut self.made),
            level: std::mem::take(&mut self.level),
            view: std::mem::take(&mut self.view),
            doc: self.doc.take(),
            pane: self.pane,
            ..Voices::with_launcher(launcher)
        };
        self.clone.backend = backend;
    }

    pub fn backend(&self) -> Backend {
        self.clone.backend
    }

    /// Makes `b` the model that says and trains from now on.
    pub fn set_backend(&mut self, b: Backend) {
        self.clone.backend = b;
    }

    /// The local model is installed for the picked backend.
    pub fn launcher_installed(&self) -> bool {
        self.launcher.installed(self.clone.backend)
    }

    /// A job (install, transcribe or train) runs.
    pub(crate) fn is_busy(&self) -> bool {
        self.busy().is_some()
    }

    fn busy(&self) -> Option<&Job> {
        self.jobs.iter().find(|j| j.running())
    }

    fn job(&self, id: u64) -> Option<&Job> {
        self.jobs.iter().find(|j| j.id == id)
    }

    /// Starts `work` on a thread as job `kind`. One job runs at a time.
    fn start<F>(
        &mut self,
        kind: &'static str,
        character: Option<&str>,
        work: F,
    ) -> Result<u64, VoiceError>
    where
        F: FnOnce(&mut dyn FnMut(&Progress), &JobCtl) -> Result<Value, VoiceError> + Send + 'static,
    {
        if let Some(j) = self.busy() {
            return Err(VoiceError::Busy(format!(
                "job {} ({}) is still running: voice.dataset.status shows it",
                j.id, j.kind
            )));
        }
        let id = self.next_job;
        self.next_job += 1;
        let shared = Arc::new(Mutex::new(Shared::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let started = Instant::now();
        let s = shared.clone();
        let ctl = JobCtl { shared: shared.clone(), cancel: cancel.clone() };
        std::thread::Builder::new()
            .name(format!("voice-{kind}"))
            .spawn(move || {
                let mut on = |p: &Progress| {
                    if let Ok(mut st) = s.lock() {
                        if let Some(t) = &p.text {
                            st.log.push(t.clone());
                            if st.log.len() > 20 {
                                st.log.remove(0);
                            }
                        }
                        // The rate runs from the stage's first count.
                        if st.progress.stage != p.stage {
                            st.feed.first = None;
                        }
                        if st.feed.first.is_none() && p.total > 0 {
                            st.feed.first = Some((Instant::now(), p.done));
                        }
                        st.progress = p.clone();
                    }
                };
                let r = work(&mut on, &ctl);
                if let Ok(mut st) = s.lock() {
                    st.ended_ms = Some(started.elapsed().as_millis() as u64);
                    st.stop = None;
                    st.outcome = Some(r.map_err(|e| {
                        if ctl.cancelled() { CANCELLED.to_owned() } else { e.to_string() }
                    }));
                }
            })
            .map_err(|e| VoiceError::Io(format!("a job thread: {e}")))?;
        // Keep the last few jobs for status.
        if self.jobs.len() >= 8 {
            self.jobs.remove(0);
        }
        self.jobs.push(Job {
            id,
            kind,
            character: character.map(str::to_owned),
            backend: self.clone.backend,
            started,
            shared,
            cancel,
        });
        Ok(id)
    }

    /// Starts installing the backend, unless it is installed or a job
    /// runs. The job's id.
    pub fn start_install(&mut self) -> Result<Option<u64>, VoiceError> {
        let b = self.clone.backend;
        if self.launcher.installed(b) {
            return Ok(None);
        }
        if let Some(j) = self.busy() {
            return Ok(Some(j.id));
        }
        let l = self.launcher.clone();
        self.start("install", None, move |on, _ctl| {
            l.install(b, on)?;
            Ok(json!({"installed": b.id()}))
        })
        .map(Some)
    }

    /// Cancels job `id`: a transcription stops before its next batch, a
    /// fine-tune at once (its sidecar is killed). An install is not
    /// stopped: it is the model every voice shares, and runs to its end.
    /// True when a running job was told to stop.
    pub fn cancel_job(&mut self, id: u64) -> bool {
        let Some(j) = self.jobs.iter().find(|j| j.id == id && j.running()) else {
            return false;
        };
        if j.kind == "install" {
            return false;
        }
        j.cancel.store(true, Ordering::SeqCst);
        let stop = j.shared.lock().ok().and_then(|mut s| s.stop.take());
        if let Some(stop) = stop {
            stop();
        }
        true
    }

    /// The job that runs, with whose it is.
    pub(super) fn running_job(&self) -> Option<(Option<String>, JobView)> {
        self.busy().map(|j| (j.character.clone(), j.view()))
    }

    /// The job that runs, and how far it is where it counts.
    pub(super) fn long_job(&self) -> Option<(u64, Option<f32>)> {
        let job = self.busy()?;
        let at = job.view().progress;
        Some((job.id, (at.total > 0).then(|| at.done as f32 / at.total as f32)))
    }

    /// Whether job `id` ended well. None while it runs, and when it was
    /// stopped.
    pub(super) fn went(&self, id: u64) -> Option<bool> {
        match self.job(id)?.view().state {
            "done" => Some(true),
            "failed" => Some(false),
            _ => None,
        }
    }

    /// Whose job `id` is.
    pub(super) fn job_of(&self, id: u64) -> Option<String> {
        self.job(id)?.character.clone()
    }

    /// Stops the job that runs ([`Voices::cancel_job`]).
    pub(super) fn stop_running(&mut self) -> bool {
        let id = self.busy().map(|j| j.id);
        id.is_some_and(|id| self.cancel_job(id))
    }

    /// Why each kind of `voice`'s jobs failed, where the last one did.
    pub(super) fn failures(&self, voice: &str) -> Vec<(&'static str, String)> {
        let mut last: BTreeMap<&'static str, &Job> = BTreeMap::new();
        for j in self.jobs.iter().filter(|j| j.character.as_deref() == Some(voice)) {
            last.insert(j.kind, j);
        }
        last.into_iter()
            .filter_map(|(kind, j)| {
                let s = j.shared.lock().ok()?;
                match &s.outcome {
                    Some(Err(why)) if j.state(&s) == "failed" => Some((kind, why.clone())),
                    _ => None,
                }
            })
            .collect()
    }

    /// Job `id` as the steps of a voice read it.
    pub fn job_view(&self, id: u64) -> Option<JobView> {
        self.job(id).map(Job::view)
    }

    /// The sidecar's state.
    pub fn sidecar_json(&self) -> Value {
        let b = self.clone.backend;
        let installing = self.jobs.iter().any(|j| j.kind == "install" && j.running());
        json!({
            "backend": b.id(),
            "backends": Backend::ALL.iter().map(|b| b.id()).collect::<Vec<_>>(),
            "state": if self.launcher.installed(b) {
                "installed"
            } else if installing {
                "installing"
            } else {
                "missing"
            },
            "dir": self.launcher.dir(b).display().to_string(),
            "trains": b.trains(),
        })
    }
}

/// Installs `backend` when it is not, inside a job.
fn ensure_installed(
    l: &Arc<dyn Launcher>,
    b: Backend,
    on: &mut dyn FnMut(&Progress),
) -> Result<(), VoiceError> {
    if !l.installed(b) {
        l.install(b, on)?;
    }
    Ok(())
}

/// The source's maps, read through the Tags tool: each map is browsed in
/// turn (as `tag.browse` does) and its sounds decoded by the audition
/// (`App::sound_clip`). The map shown before is put back after as it was,
/// its document whole (the tag selected in it, its preview): browsing it
/// again by name would read a fresh document with nothing selected, and
/// the tag page open on it would lose its tag.
pub struct AppLines<'a> {
    app: &'a mut App,
    /// The browsed map shown before, taken whole; `None` when the open
    /// map was shown.
    before: Option<super::tag_browse::Browse>,
    /// Whether a map was browsed here.
    moved: bool,
}

impl<'a> AppLines<'a> {
    pub fn new(app: &'a mut App) -> AppLines<'a> {
        AppLines { app, before: None, moved: false }
    }

    fn show(&mut self, map: &str) -> Result<(), String> {
        if self
            .app
            .shown_map_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(map))
        {
            return Ok(());
        }
        if !self.moved {
            self.moved = true;
            self.before = self.app.tag_browse.take();
        }
        self.app.inline(|app| app.browse_tags(Some(map)));
        if self
            .app
            .shown_map_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(map))
        {
            Ok(())
        } else {
            Err(format!("{map} did not open"))
        }
    }
}

impl Drop for AppLines<'_> {
    fn drop(&mut self) {
        if !self.moved {
            return;
        }
        match self.before.take() {
            Some(browse) => self.app.tag_browse = Some(browse),
            None => self.app.browse_tags(None),
        }
    }
}

impl LineSource for AppLines<'_> {
    fn maps(&mut self) -> Vec<String> {
        let maps = self.app.maps().to_vec();
        if maps.is_empty() {
            self.app
                .shown_map_name()
                .map(str::to_owned)
                .into_iter()
                .collect()
        } else {
            maps
        }
    }

    fn dialogue(&mut self, map: &str) -> Result<Vec<DialogueSound>, String> {
        self.show(map)?;
        let tags = self.app.sound_tags().map_err(|e| e.to_string())?;
        Ok(tags
            .into_iter()
            .filter(|t| dataset::is_dialogue(&t.name))
            .map(|t| DialogueSound {
                id: t.id.0,
                name: t.name,
                class: t.class,
            })
            .collect())
    }

    fn subtitles(&mut self, map: &str) -> Result<Vec<(String, String)>, String> {
        self.show(map)?;
        let mut m = self.app.open_shown_map()?;
        dataset::subtitles_of(&mut m)
    }

    fn permutations(&mut self, map: &str, s: &DialogueSound) -> Result<usize, String> {
        self.show(map)?;
        let info = self
            .app
            .sound_info(TagId(s.id))
            .map_err(|e| e.to_string())?;
        Ok(info.ranges.first().map_or(0, Vec::len))
    }

    fn decode(&mut self, map: &str, s: &DialogueSound, p: usize) -> Result<Decoded, String> {
        self.show(map)?;
        let c = self
            .app
            .sound_clip(TagId(s.id), 0, p)
            .map_err(|e| e.to_string())?;
        Ok(Decoded {
            rate: c.rate,
            channels: c.channels,
            pcm: c.pcm.to_vec(),
        })
    }
}

/// The source's maps read on a worker (the setup's dataset step): each
/// map opened from its file in turn, its sounds' headers, subtitles and
/// permutations read and decoded there, as [`AppLines`] reads them
/// through the Tags tool. Nothing of the App is touched: the window
/// draws on while it reads.
pub(super) struct MapLines {
    locator: super::tag_browse::Locator,
    /// The source's path, for the codec tables a WMA sound needs.
    source: Option<PathBuf>,
    tables: Option<Option<Arc<wma::Tables>>>,
    open: Option<OpenMap>,
}

/// The map [`MapLines`] reads now.
struct OpenMap {
    name: String,
    map: super::tag_browse::AnyMap,
    files: assets::ResourceFiles,
    gestalt: Option<tags::sound::Gestalt>,
    sounds: BTreeMap<u32, (tags::sound::SoundHeader, tags::sound::Sound)>,
}

impl MapLines {
    pub(super) fn new(locator: super::tag_browse::Locator, source: Option<PathBuf>) -> MapLines {
        MapLines { locator, source, tables: None, open: None }
    }

    fn at(&mut self, name: &str) -> Result<&mut OpenMap, String> {
        if !self.open.as_ref().is_some_and(|o| o.name.eq_ignore_ascii_case(name)) {
            let (map, files) = self.locator.open_map(name)?;
            self.open = Some(OpenMap { name: name.to_owned(), map, files, gestalt: None, sounds: BTreeMap::new() });
        }
        Ok(self.open.as_mut().expect("open"))
    }

    /// Sound `id` of map `name`: its header and its resolved ranges.
    fn sound(&mut self, name: &str, id: u32) -> Result<(), String> {
        let o = self.at(name)?;
        if o.sounds.contains_key(&id) {
            return Ok(());
        }
        if o.gestalt.is_none() {
            o.gestalt = Some(tags::sound::Gestalt::read(&mut o.map).map_err(|e| format!("{name}: {e}"))?);
        }
        let header = tags::sound::read_header(&mut o.map, TagId(id)).map_err(|e| e.to_string())?;
        let sound = o.gestalt.as_ref().expect("gestalt").resolve(&header).map_err(|e| e.to_string())?;
        o.sounds.insert(id, (header, sound));
        Ok(())
    }

    /// The codec tables, read once from the source's executable.
    fn tables(&mut self) -> Option<Arc<wma::Tables>> {
        if self.tables.is_none() {
            let t = self.source.as_ref().and_then(|path| {
                let source = editor_core::MapSource::open(path).ok()?;
                let (_, xbe) = source.executable().ok()?;
                super::audition::load_tables(&xbe).ok().map(Arc::new)
            });
            self.tables = Some(t);
        }
        self.tables.clone().flatten()
    }
}

impl LineSource for MapLines {
    fn maps(&mut self) -> Vec<String> {
        self.locator.names()
    }

    fn dialogue(&mut self, map: &str) -> Result<Vec<DialogueSound>, String> {
        let o = self.at(map)?;
        let ids: Vec<(TagId, String)> = o
            .map
            .tags()
            .iter()
            .filter(|t| t.group.0 == *b"snd!")
            .filter_map(|t| Some((t.id, t.name.clone()?)))
            .filter(|(_, n)| dataset::is_dialogue(n))
            .collect();
        Ok(ids
            .into_iter()
            .filter_map(|(id, name)| {
                let h = tags::sound::read_header(&mut o.map, id).ok()?;
                Some(DialogueSound { id: id.0, name, class: h.class })
            })
            .collect())
    }

    fn subtitles(&mut self, map: &str) -> Result<Vec<(String, String)>, String> {
        dataset::subtitles_of(&mut self.at(map)?.map)
    }

    fn permutations(&mut self, map: &str, s: &DialogueSound) -> Result<usize, String> {
        self.sound(map, s.id)?;
        let o = self.open.as_ref().expect("open");
        Ok(o.sounds[&s.id].1.ranges.first().map_or(0, |r| r.permutations.len()))
    }

    fn decode(&mut self, map: &str, s: &DialogueSound, p: usize) -> Result<Decoded, String> {
        self.sound(map, s.id)?;
        let wants = {
            let o = self.open.as_ref().expect("open");
            super::audition::needs_executable(&o.sounds[&s.id].0)
        };
        let tables = if wants { self.tables() } else { None };
        let o = self.open.as_mut().expect("open");
        let (header, sound) = &o.sounds[&s.id];
        let perm = sound
            .ranges
            .first()
            .and_then(|r| r.permutations.get(p))
            .ok_or_else(|| format!("no permutation {p}"))?;
        let c = super::audition::decode_permutation(
            header,
            o.gestalt.as_ref().expect("gestalt"),
            perm,
            &mut super::audition::Raw(&mut o.files),
            tables.as_deref(),
        )
        .map_err(|e| e.to_string())?;
        Ok(Decoded { rate: c.rate, channels: c.channels, pcm: c.pcm.to_vec() })
    }
}

/// A line source as a job reads it: the build's place as the job's
/// progress (`dataset`, maps read of all, the map read next as its text)
/// and its clips found in the feed, and the job's cancel between maps.
struct Watched<'a> {
    inner: &'a mut dyn LineSource,
    ctl: &'a JobCtl,
    on: &'a mut dyn FnMut(&Progress),
}

impl LineSource for Watched<'_> {
    fn maps(&mut self) -> Vec<String> {
        self.inner.maps()
    }
    fn dialogue(&mut self, map: &str) -> Result<Vec<DialogueSound>, String> {
        self.inner.dialogue(map)
    }
    fn subtitles(&mut self, map: &str) -> Result<Vec<(String, String)>, String> {
        self.inner.subtitles(map)
    }
    fn permutations(&mut self, map: &str, s: &DialogueSound) -> Result<usize, String> {
        self.inner.permutations(map, s)
    }
    fn decode(&mut self, map: &str, s: &DialogueSound, p: usize) -> Result<Decoded, String> {
        self.inner.decode(map, s, p)
    }
    fn cancelled(&self) -> bool {
        self.ctl.cancelled()
    }
    fn reading(&mut self, done: usize, maps: usize, clips: usize, map: &str) {
        self.ctl.found(clips as u64);
        let mut p = Progress::new("dataset", done as u64, maps as u64);
        p.text = (!map.is_empty()).then(|| format!("reading {map}"));
        (self.on)(&p);
    }
}

/// What `voice.dataset.build` is asked for.
#[derive(Clone, Debug, Default)]
pub struct BuildParams {
    pub character: String,
    /// Tag path pieces to use instead of the character's rules.
    pub paths: Option<Vec<String>>,
    pub options: Options,
    /// Transcribe the clips with no subtitle (a background job).
    pub asr: bool,
}

impl App {
    /// `<data root>/voices`.
    pub fn voices_dir(&self) -> PathBuf {
        self.data_root().join("voices")
    }

    /// Starts a new line for the game sound `tag`: the batch gets a row
    /// whose target is it, said by the voice its path maps to, unless a
    /// row already targets it (one row per sound, however often this is
    /// asked). The row's id.
    pub fn sound_new_line(&mut self, tag: &str) -> u64 {
        let voice = super::links::voice_of(tag);
        let batch = &mut self.voices.batch;
        if let Some(row) = batch.rows.iter().find(|r| r.tag.as_deref() == Some(tag)) {
            return row.id;
        }
        let id = batch.add("", voice, "");
        if let Some(row) = batch.rows.iter_mut().find(|r| r.id == id) {
            row.tag = Some(tag.to_owned());
        }
        id
    }

    /// The batch's rows whose target is the game sound `tag`.
    pub fn sound_lines(&self, tag: &str) -> Vec<&super::voice_batch::Row> {
        self.voices
            .batch
            .rows
            .iter()
            .filter(|r| r.tag.as_deref() == Some(tag))
            .collect()
    }

    /// What a voice's row says (`voice:<id>`): `None` for an id that is
    /// no character and not [`ANNOUNCER`].
    pub fn voice_status(&self, id: &str) -> Option<VoiceStatus> {
        if id == ANNOUNCER {
            return Some(VoiceStatus {
                id: ANNOUNCER.to_owned(),
                name: "Announcer".to_owned(),
                built: true,
                minutes: 0.0,
                pending: 0,
                tuned: false,
            });
        }
        let name = self.voice_name(id)?;
        let dir = self.voices_dir().join(id);
        let lines = dataset::read_manifest(&dir.join(dataset::MANIFEST)).ok();
        let s = lines.as_deref().map(dataset::summarize);
        Some(VoiceStatus {
            id: id.to_owned(),
            name,
            built: lines.is_some(),
            minutes: s.as_ref().map_or(0.0, |s| s.minutes()),
            pending: s.as_ref().map_or(0, |s| s.pending_asr),
            tuned: crate::voice::clone::trained(&dir, self.voices.backend()).is_some(),
        })
    }

    /// Every voice: each character of the table, then the announcer, then
    /// the user's own.
    pub fn voice_statuses(&self) -> Vec<VoiceStatus> {
        CHARACTERS
            .iter()
            .map(|c| c.id.to_owned())
            .chain([ANNOUNCER.to_owned()])
            .chain(self.own_voices())
            .filter_map(|id| self.voice_status(&id))
            .collect()
    }

    /// The **Voices** kind of `asset.list`: a row per voice with its
    /// dataset state, every word of `text` matching its name, id, state
    /// or what a voice is for (voice, character clone, dialogue). The answer has the shape of `assets::list`'s.
    pub fn voice_asset_list(&self, text: &str, limit: usize) -> Value {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let rows: Vec<Value> = self
            .voice_statuses()
            .into_iter()
            .filter(|v| {
                // Also found by what a voice is for.
                let character = if v.id == ANNOUNCER { "" } else { "character" };
                let hay = format!("{} {} {} voice voices clone dialogue {character}", v.name, v.id, v.state())
                    .to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .map(|v| {
                json!({
                    "asset": format!("voice:{}", v.id),
                    "root": "voices",
                    "kind": "Voices",
                    "name": v.name,
                    "id": v.id,
                    "state": v.state(),
                    "badge": v.state(),
                    "built": v.built,
                    "minutes": v.minutes,
                    "pending_asr": v.pending,
                    "tuned": v.tuned,
                    "label": v.label(),
                })
            })
            .collect();
        let total = rows.len();
        let shown: Vec<Value> = rows.into_iter().take(limit).collect();
        json!({
            "root": "voices",
            "rows": shown,
            "total": total,
            "limit": limit,
            "truncated": total > limit,
            "maps": [],
            "kinds": super::assets::kind_names(),
            "problems": [],
        })
    }

    /// Opens the voice document of `id` (a character or [`ANNOUNCER`]) and
    /// brings it to the front. A voice that is not set up opens on its
    /// Setup, one that is on its Lines; the one already open keeps its
    /// pane. The voice becomes the batch's default, so a line added in the
    /// document is said by it.
    pub fn open_voice(&mut self, id: &str) {
        let Some(status) = self.voice_status(id) else {
            return self.error(format!(
                "{id:?} is not a voice: a character of the Voices kind, or {ANNOUNCER}"
            ));
        };
        if self.voices.doc.as_deref() != Some(id) {
            self.voices.pane = if status.needs_setup() { Pane::Setup } else { Pane::Lines };
            self.voices.view = Default::default();
            // Its own line is the open one: the last that was started.
            let nl = &mut self.voices.new_lines;
            let own = |d: &&super::new_line::Draft| d.character.as_deref() == Some(id);
            if nl.open.and_then(|n| nl.draft(n)).filter(|d| own(d)).is_none() {
                nl.open = nl.drafts.iter().rev().find(own).map(|d| d.id);
            }
        }
        if !status.is_announcer() {
            self.voices.batch.default_character = id.to_owned();
        }
        self.voices.doc = Some(id.to_owned());
        self.open_doc(Doc::Voice);
    }

    /// Runs `f` over the dataset source: the tests' invented maps, else
    /// the source's maps through the Tags tool.
    pub(super) fn with_lines<T>(&mut self, f: impl FnOnce(&mut dyn LineSource) -> T) -> T {
        if let Some(l) = self.voices.lines.clone() {
            let mut l = l.lock().expect("the line source");
            return f(&mut *l);
        }
        let mut lines = AppLines::new(self);
        f(&mut lines)
    }

    /// The known characters, with how many tags each has in `map` (or
    /// every map of the source), and the speaker codes and folders found.
    pub fn voice_characters(&mut self, map: Option<&str>) -> Value {
        let voices = self.voices_dir();
        let maps_given = map.map(|m| vec![m.to_owned()]);
        let (tags, failed, read) = self.with_lines(|src| {
            let maps = maps_given.unwrap_or_else(|| src.maps());
            let mut tags: BTreeMap<String, String> = BTreeMap::new();
            let mut failed = Vec::new();
            let mut read = 0;
            for m in maps {
                match src.dialogue(&m) {
                    Ok(s) => {
                        read += 1;
                        for d in s {
                            tags.entry(dataset::norm(&d.name)).or_insert(m.clone());
                        }
                    }
                    Err(e) => failed.push(json!({"map": m, "why": e})),
                }
            }
            (tags, failed, read)
        });
        let mut speakers: BTreeMap<(&'static str, String), (usize, String)> = BTreeMap::new();
        for t in tags.keys() {
            if let Some(k) = dataset::speaker_of(t) {
                let e = speakers.entry(k).or_insert((0, t.clone()));
                e.0 += 1;
            }
        }
        let mut speakers: Vec<_> = speakers.into_iter().collect();
        speakers.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(&b.0)));
        let characters: Vec<Value> = CHARACTERS
            .iter()
            .map(|c| {
                let rules = Rules::of(c);
                let n = tags.keys().filter(|t| rules.matches(t)).count();
                let dir = voices.join(c.id);
                let ds = dataset::read_manifest(&dir.join(dataset::MANIFEST))
                    .ok()
                    .map(|l| dataset::summarize(&l).json());
                json!({
                    "id": c.id,
                    "name": c.name,
                    "rules": rules.json(),
                    "tags": n,
                    "dataset": ds,
                    "trained": crate::voice::clone::trained(&dir, self.voices.backend()).is_some(),
                })
            })
            .collect();
        let mut v = json!({
            "characters": characters,
            "dialogue_tags": tags.len(),
            "speakers": speakers.iter().take(60).map(|((kind, key), (n, sample))| json!({
                "kind": kind, "key": key, "tags": n, "sample": sample,
            })).collect::<Vec<_>>(),
            "maps_read": read,
            "maps_failed": failed,
        });
        if read == 0 {
            v["why"] = json!("no map was read: open a disc or a folder of maps first");
        }
        v
    }

    /// Builds `p.character`'s dataset, and starts transcribing its clips
    /// without a subtitle when `p.asr`.
    pub fn voice_dataset_build(&mut self, p: BuildParams) -> Result<Value, VoiceError> {
        let rules = self.voice_rules(&p.character, p.paths.as_deref())?;
        if let Some(j) = self.voices.busy() {
            return Err(VoiceError::Busy(format!(
                "job {} ({}) is still running: build when it is done",
                j.id, j.kind
            )));
        }
        let dir = self.voices_dir().join(&p.character);
        let character = p.character.clone();
        let options = p.options.clone();
        let report =
            self.with_lines(|src| dataset::build(src, &character, &rules, &options, &dir))?;
        if report.maps_read == 0 {
            return Err(VoiceError::Setup(
                "no map was read: open a disc or a folder of maps first".into(),
            ));
        }
        let summary = dataset::summarize(&report.lines);
        let asr_job = if p.asr && summary.pending_asr > 0 {
            Some(self.start_asr(&p.character)?)
        } else {
            None
        };
        Ok(json!({
            "character": p.character,
            "dir": dir.display().to_string(),
            "manifest": dir.join(dataset::MANIFEST).display().to_string(),
            "rules": rules.json(),
            "tags": report.tags,
            "decoded": report.decoded,
            "kept": report.lines.len(),
            "dropped": report.dropped,
            "dropped_examples": report.dropped_examples.iter().map(|(t, w)| json!({"tag": t, "why": w})).collect::<Vec<_>>(),
            "maps_read": report.maps_read,
            "maps_failed": report.maps_failed.iter().map(|(m, w)| json!({"map": m, "why": w})).collect::<Vec<_>>(),
            "subtitles": report.subtitles,
            "dataset": summary.json(),
            "asr_job": asr_job,
        }))
    }

    /// Starts the job that builds `character`'s dataset off the UI thread
    /// (the setup's first step): every map of the open source read on the
    /// job's thread ([`MapLines`], or the tests' line source), its
    /// progress the maps read of all and the clips kept, cancelled between
    /// maps. `None` when there is no source to read on a worker (a lone
    /// open scenario): [`App::voice_dataset_build`] reads it here instead.
    /// `maps` are the maps read; every one when `None`.
    pub(crate) fn start_dataset(&mut self, character: &str, maps: Option<Vec<String>>) -> Result<Option<u64>, VoiceError> {
        let rules = self.voice_rules(character, None)?;
        let dir = self.voices_dir().join(character);
        let fake = self.voices.lines.clone();
        let locator = match (&fake, self.source.as_ref()) {
            (Some(_), _) => None,
            (None, Some(source)) => {
                let names = self.maps().to_vec();
                Some((super::tag_browse::Locator::new(source, &names), source.path().to_path_buf()))
            }
            (None, None) => return Ok(None),
        };
        let c = character.to_owned();
        self.voices
            .start("dataset", Some(character), move |on, ctl| {
                let opts = Options { maps, ..Options::default() };
                let report = match (fake, locator) {
                    (Some(l), _) => {
                        let mut l = l.lock().map_err(|_| VoiceError::Io("the line source".into()))?;
                        let mut w = Watched { inner: &mut *l, ctl, on };
                        dataset::build(&mut w, &c, &rules, &opts, &dir)?
                    }
                    (None, Some((locator, source))) => {
                        let mut m = MapLines { locator, source: Some(source), tables: None, open: None };
                        let mut w = Watched { inner: &mut m, ctl, on };
                        dataset::build(&mut w, &c, &rules, &opts, &dir)?
                    }
                    (None, None) => unreachable!("a source is checked before the job"),
                };
                if report.maps_read == 0 {
                    return Err(VoiceError::Setup("no map was read: open a disc or a folder of maps first".into()));
                }
                Ok(json!({
                    "kept": report.lines.len(),
                    "tags": report.tags,
                    "maps_read": report.maps_read,
                    "dataset": dataset::summarize(&report.lines).json(),
                }))
            })
            .map(Some)
    }

    /// Starts the transcription of `character`'s clips that have no text,
    /// when there are any.
    pub(crate) fn start_asr_if_pending(&mut self, character: &str) -> Result<Option<u64>, VoiceError> {
        let manifest = self.voices_dir().join(character).join(dataset::MANIFEST);
        let lines = dataset::read_manifest(&manifest)?;
        if dataset::summarize(&lines).pending_asr == 0 {
            return Ok(None);
        }
        self.start_asr(character).map(Some)
    }

    /// Starts the job that transcribes `character`'s clips with no text.
    pub(crate) fn start_asr(&mut self, character: &str) -> Result<u64, VoiceError> {
        let language = self.voice_language(character);
        let l = self.voices.launcher.clone();
        let b = self.voices.backend();
        let manifest = self.voices_dir().join(character).join(dataset::MANIFEST);
        self.voices.start("transcribe", Some(character), move |on, ctl| {
            ensure_installed(&l, b, on)?;
            let mut side = l.launch(b)?;
            ctl.stop_with(side.stopper());
            let mut lines = dataset::read_manifest(&manifest)?;
            let pending: Vec<usize> = (0..lines.len())
                .filter(|&i| lines[i].text_from == TextFrom::Pending)
                .collect();
            let total = pending.len() as u64;
            let (mut heard, mut empty) = (0, 0);
            for (n, batch) in pending.chunks(ASR_BATCH).enumerate() {
                if ctl.cancelled() {
                    return Err(VoiceError::Model(CANCELLED.into()));
                }
                let files: Vec<String> = batch
                    .iter()
                    .map(|&i| lines[i].path.display().to_string())
                    .collect();
                let done = (n * ASR_BATCH) as u64;
                let r = side.call(
                    "transcribe",
                    json!({"files": files, "language": language}),
                    &mut |p| {
                        on(&Progress {
                            stage: "transcribe".into(),
                            done: done + p.done,
                            total,
                            text: p.text.clone(),
                        })
                    },
                )?;
                let texts = r["texts"].as_array().cloned().unwrap_or_default();
                for &i in batch {
                    let path = lines[i].path.display().to_string();
                    let text = texts
                        .iter()
                        .find(|t| t["path"].as_str() == Some(path.as_str()))
                        .and_then(|t| t["text"].as_str())
                        .and_then(dataset::clean_text);
                    match text {
                        Some(t) => {
                            lines[i].text = Some(t);
                            lines[i].text_from = TextFrom::Asr;
                            heard += 1;
                        }
                        None => {
                            lines[i].text = None;
                            lines[i].text_from = TextFrom::None;
                            empty += 1;
                        }
                    }
                    ctl.heard(Heard {
                        at: Instant::now(),
                        name: dataset::leaf(&lines[i].source_tag).to_owned(),
                        text: lines[i].text.clone(),
                        duration_ms: lines[i].duration_ms,
                        envelope: envelope_of(&lines[i].path),
                    });
                }
                // Kept after every batch: a stopped job loses one batch.
                dataset::write_manifest(&manifest, &lines)?;
                on(&Progress::new(
                    "transcribe",
                    done + batch.len() as u64,
                    total,
                ));
            }
            Ok(json!({"transcribed": heard, "heard_nothing": empty}))
        })
    }

    /// The sidecar, the jobs, and `character`'s dataset (or every
    /// character's that has one).
    pub fn voice_dataset_status(&self, character: Option<&str>) -> Result<Value, VoiceError> {
        if let Some(c) = character {
            dataset::check_id(c)?;
        }
        let voices = self.voices_dir();
        let ids: Vec<String> = match character {
            Some(c) => vec![c.to_owned()],
            None => std::fs::read_dir(&voices)
                .map(|rd| {
                    let mut v: Vec<String> = rd
                        .flatten()
                        .filter(|e| e.path().join(dataset::MANIFEST).is_file())
                        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
                        .collect();
                    v.sort();
                    v
                })
                .unwrap_or_default(),
        };
        let datasets: Vec<Value> = ids
            .iter()
            .map(|c| {
                let dir = voices.join(c);
                let mut v = json!({
                    "character": c,
                    "dir": dir.display().to_string(),
                    "built": dir.join(dataset::MANIFEST).is_file(),
                });
                if let Ok(lines) = dataset::read_manifest(&dir.join(dataset::MANIFEST)) {
                    v["dataset"] = dataset::summarize(&lines).json();
                }
                if let Some(s) = std::fs::read(dir.join(dataset::SUMMARY))
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                {
                    v["build"] = json!({
                        "tags": s["tags"], "decoded": s["decoded"], "dropped": s["dropped"],
                        "maps_read": s["maps_read"], "maps_failed": s["maps_failed"],
                    });
                }
                v["model"] = match crate::voice::clone::trained(&dir, self.voices.backend()) {
                    Some((t, w)) => {
                        json!({"trained": true, "checkpoint": w.display().to_string(), "record": t})
                    }
                    None => json!({"trained": false}),
                };
                v
            })
            .collect();
        let jobs: Vec<Value> = self.voices.jobs.iter().rev().map(Job::json).collect();
        Ok(json!({
            "sidecar": self.voices.sidecar_json(),
            "job": jobs.first().cloned(),
            "jobs": jobs,
            "datasets": datasets,
        }))
    }

    /// One job's state.
    pub fn voice_job(&self, id: u64) -> Option<Value> {
        self.voices.job(id).map(Job::json)
    }

    /// Starts fine-tuning `character`'s clone on its dataset. `steps`
    /// overrides the sidecar's default; `min_minutes` the least speech.
    pub fn voice_clone_train(
        &mut self,
        character: &str,
        steps: Option<u64>,
        min_minutes: Option<f64>,
    ) -> Result<Value, VoiceError> {
        dataset::check_id(character)?;
        let b = self.voices.backend();
        if !b.trains() {
            return Err(VoiceError::Invalid(format!(
                "backend {} has no fine-tune here: it clones from a reference only",
                b.id()
            )));
        }
        self.voices.launcher.speaks(b)?;
        if let Some(j) = self.voices.busy() {
            return Err(VoiceError::Busy(format!(
                "job {} ({}) is still running: voice.dataset.status shows it",
                j.id, j.kind
            )));
        }
        let dir = self.voices_dir().join(character);
        let lines = dataset::read_manifest(&dir.join(dataset::MANIFEST)).map_err(|_| {
            VoiceError::Setup(format!(
                "{character} has no dataset yet: build it first (voice.dataset.build)"
            ))
        })?;
        let s = dataset::summarize(&lines);
        let need = min_minutes.unwrap_or(MIN_TRAIN_MINUTES);
        if s.minutes() < need {
            return Err(VoiceError::Setup(format!(
                "{character}'s dataset has {} minutes of speech with text ({} lines, {} waiting for transcription); a fine-tune needs {need}",
                s.minutes(),
                s.usable,
                s.pending_asr
            )));
        }
        // The lines it trains on, as their own manifest.
        let usable: Vec<_> = lines.into_iter().filter(|l| l.usable()).collect();
        let train = dir.join("model").join("train.jsonl");
        dataset::write_manifest(&train, &usable)?;
        let out = dir.join("model");
        let maker = self.voice_maker(Engine::Clone);
        let lesson = Lesson { voice: character.to_owned(), manifest: train, out: out.clone(), steps };
        let (minutes, count) = (s.minutes(), s.usable);
        let id = self.voices.start("train", Some(character), move |on, ctl| {
            ctl.per_epoch(count as u64);
            // The progress text carries the mean loss.
            let mut heard = |p: &Progress| {
                if p.stage == "train"
                    && let Some(loss) = loss_of(p)
                {
                    ctl.loss(p.done, loss);
                }
                on(p)
            };
            let learnt = maker.train(&lesson, &mut heard, &|stop| ctl.stop_with(stop))?;
            if ctl.cancelled() {
                return Err(VoiceError::Model(CANCELLED.into()));
            }
            let record = json!({
                "backend": b.id(),
                "checkpoint": learnt.weights.display().to_string(),
                "steps": learnt.steps,
                "lines": count,
                "minutes": minutes,
            });
            write_atomic(&out.join(TRAINED), record.to_string().as_bytes())?;
            Ok(record)
        })?;
        Ok(json!({
            "job": id,
            "state": "running",
            "character": character,
            "backend": b.id(),
            "lines": count,
            "minutes": minutes,
        }))
    }

    /// Before the clone says a line that is not cached: installed (else
    /// the install starts and the line is refused), and the character's
    /// clone pointed at the data root.
    pub(crate) fn voice_clone_ready(&mut self) -> Result<(), VoiceError> {
        self.voices.clone.voices_dir = self.voices_dir();
        self.voices.launcher.speaks(self.voices.backend())?;
        if self.voices.launcher.installed(self.voices.backend()) {
            return Ok(());
        }
        let job = self.voices.start_install()?;
        Err(VoiceError::Setup(format!(
            "the local voice model ({}) is being installed{}: watch voice.dataset.status and ask again when its state is installed",
            self.voices.backend().id(),
            job.map(|j| format!(" (job {j})")).unwrap_or_default()
        )))
    }
}
