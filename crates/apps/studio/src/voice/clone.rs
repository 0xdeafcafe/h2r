//! The local clone of a game character as a [`VoiceSource`]: the line is
//! said by the sidecar's model ([`super::sidecar`]) from one of the
//! character's own lines as the reference (its delivery is what the clone
//! copies), with the character's fine-tuned weights when
//! `voice.clone.train` has made them. The request's `voice` is the
//! character's id. docs/apps/studio/voice-cloning.md, "How it works".
//!
//! The model answers at the dataset's 24 kHz; the line is brought to
//! [`audio::RATE`] here, so the rest of the Announcer's pipeline (trim,
//! normalise, save, play, `voice.commit`) is the one Fish Audio's lines go
//! through.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use content_hash::Sha256;
use serde_json::{Value, json};

use super::dataset::{self, Line};
use super::maker::{Learnt, Lesson, Maker, NEEDS_MINUTES, Standing, StopWith};
use super::sidecar::{Backend, Launcher, Progress, Sidecar};
use super::{Pcm, Request, VoiceError, VoiceSource, audio};

/// A character's fine-tune record, in `<character>/model/`.
pub const TRAINED: &str = "trained.json";

/// The clone. A copy shares the running sidecar, so a take can be said on
/// another thread.
#[derive(Clone)]
pub struct CloneVoice {
    launcher: Arc<dyn Launcher>,
    pub backend: Backend,
    /// `<data root>/voices`: the characters' directories.
    pub voices_dir: PathBuf,
    /// The running sidecar, kept between lines (the model stays loaded).
    sidecar: Arc<Mutex<Option<(Backend, Box<dyn Sidecar>)>>>,
    /// The reference the last line was said from.
    last_reference: Arc<Mutex<Option<Line>>>,
}

impl CloneVoice {
    pub fn new(launcher: Arc<dyn Launcher>, backend: Backend, voices_dir: PathBuf) -> CloneVoice {
        CloneVoice {
            launcher,
            backend,
            voices_dir,
            sidecar: Arc::default(),
            last_reference: Arc::default(),
        }
    }

    pub fn launcher(&self) -> &Arc<dyn Launcher> {
        &self.launcher
    }

    /// The reference the last line was said from.
    pub fn last_reference(&self) -> Option<Line> {
        self.last_reference.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The character's fine-tune, when it was made for this backend and
    /// its weights are there: the record and the weights' path.
    pub fn trained(&self, character: &str) -> Option<(Value, PathBuf)> {
        trained(&self.voices_dir.join(character), self.backend)
    }

    /// What says a character's lines, for the cache key: the backend, and
    /// a digest of the fine-tune's record when there is one.
    pub fn model_tag(&self, character: &str) -> String {
        match self.trained(character) {
            Some((v, _)) => {
                let h = Sha256::of(v.to_string().as_bytes()).to_string();
                format!("{}.ft-{}", self.backend.id(), &h[..8])
            }
            None => self.backend.id().to_owned(),
        }
    }

    /// Asks the running sidecar to say `params`, started if there is none.
    fn ask(&self, params: Value, stop_with: StopWith<'_>) -> Result<Value, VoiceError> {
        let mut slot = self.sidecar.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_none_or(|(b, _)| *b != self.backend) {
            *slot = Some((self.backend, self.launcher.launch_speaker(self.backend)?));
        }
        let side = &mut slot.as_mut().expect("launched").1;
        stop_with(side.stopper());
        let answer = side.call("say", params, &mut |_| {});
        stop_with(None);
        if answer.is_err() {
            // A sidecar that failed may be gone: start a new one next time.
            *slot = None;
        }
        answer
    }
}

/// The fine-tune in `dir/model` for `backend`.
pub fn trained(dir: &Path, backend: Backend) -> Option<(Value, PathBuf)> {
    let bytes = std::fs::read(dir.join("model").join(TRAINED)).ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    if v["backend"].as_str() != Some(backend.id()) {
        return None;
    }
    let weights = PathBuf::from(v["checkpoint"].as_str()?);
    weights.exists().then_some((v, weights))
}

/// The request the sidecar's `say` is sent.
pub fn say_params(
    backend: Backend,
    req: &Request,
    reference: &Line,
    checkpoint: Option<&Path>,
    out: &Path,
) -> Value {
    json!({
        "backend": backend.id(),
        "text": req.text,
        "speed": req.speed,
        "reference": {
            "path": reference.path.display().to_string(),
            "text": reference.text,
        },
        "checkpoint": checkpoint.map(|p| p.display().to_string()),
        "seed": req.seed,
        "out": out.display().to_string(),
    })
}

impl Maker for CloneVoice {
    fn id(&self) -> &'static str {
        "local"
    }

    /// Written into packages, so it is one name on every system: whoever
    /// shows it says it in this one's words (`host_shell::words`).
    fn name(&self) -> &'static str {
        "This Mac"
    }

    fn stays(&self) -> bool {
        true
    }

    fn standing(&self, voice: &str) -> Standing {
        let can = self.launcher.speaks(self.backend).map_err(|e| e.readable());
        let dir = self.voices_dir.join(voice);
        let built = dir.join(dataset::MANIFEST).is_file();
        let say = can.and_then(|()| {
            if built { Ok(()) } else { Err("It has no lines to copy the voice from yet. Set it up first".to_owned()) }
        });
        // The voice it starts from can still be to fetch: Teach does it.
        let train = self.launcher.teaches(self.backend).map_err(|e| e.readable());
        let learnt = self.trained(voice).map(|(v, _)| {
            let minutes = v["minutes"].as_f64().unwrap_or(0.0);
            match v["steps"].as_u64() {
                Some(steps) => format!("{steps} steps on {minutes:.1} minutes"),
                None => format!("{minutes:.1} minutes"),
            }
        });
        Standing { say, train, needs_minutes: NEEDS_MINUTES, learnt }
    }

    fn train(&self, lesson: &Lesson, on: &mut dyn FnMut(&Progress), stop_with: StopWith<'_>) -> Result<Learnt, VoiceError> {
        self.launcher.speaks(self.backend)?;
        if !self.launcher.says(self.backend) {
            self.launcher.install(self.backend, on)?;
        }
        // One copy of the model at a time: the one that says lines goes.
        *self.sidecar.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let mut side = self.launcher.launch_speaker(self.backend)?;
        stop_with(side.stopper());
        let mut params = json!({
            "backend": self.backend.id(),
            "manifest": lesson.manifest.display().to_string(),
            "out": lesson.out.display().to_string(),
        });
        if let Some(n) = lesson.steps {
            params["steps"] = json!(n);
        }
        if let Some(hear) = &lesson.hear {
            params["say"] = json!(hear.words.display().to_string());
            params["every"] = json!(hear.every);
            params["like"] = json!(hear.like);
        }
        let r = side.call("train", params, on)?;
        let weights = r["checkpoint"].as_str().ok_or_else(|| VoiceError::Model("the fine-tune named no checkpoint".into()))?;
        Ok(Learnt { weights: PathBuf::from(weights), steps: r["steps"].as_u64() })
    }

    fn take(&self, req: &Request, stop_with: StopWith<'_>) -> Result<Pcm, VoiceError> {
        dataset::check_id(&req.voice)?;
        self.launcher.speaks(self.backend)?;
        if !self.launcher.says(self.backend) {
            return Err(VoiceError::Setup(format!(
                "the local voice model ({}) is not installed",
                self.backend.id()
            )));
        }
        let dir = self.voices_dir.join(&req.voice);
        let lines = dataset::read_manifest(&dir.join(dataset::MANIFEST)).map_err(|_| {
            VoiceError::Setup(format!(
                "{} has no dataset yet: build it first (voice.dataset.build {{character: \"{}\"}})",
                req.voice, req.voice
            ))
        })?;
        let reference = dataset::pick_reference(&lines, req.reference.as_deref())?.clone();
        let checkpoint = self.trained(&req.voice).map(|(_, p)| p);
        let out = dir.join("tmp").join(format!("{}.wav", req.key()));
        if let Some(d) = out.parent() {
            std::fs::create_dir_all(d)
                .map_err(|e| VoiceError::Io(format!("{}: {e}", d.display())))?;
        }
        let params = say_params(self.backend, req, &reference, checkpoint.as_deref(), &out);
        self.ask(params, stop_with)?;
        let bytes = std::fs::read(&out).map_err(|e| {
            VoiceError::Model(format!(
                "the voice sidecar wrote no audio to {}: {e}",
                out.display()
            ))
        })?;
        let _ = std::fs::remove_file(&out);
        let said = audio::read_wav(&bytes)?;
        if said.samples.is_empty() {
            return Err(VoiceError::Audio("the local voice said nothing".into()));
        }
        *self.last_reference.lock().unwrap_or_else(|e| e.into_inner()) = Some(reference);
        Ok(Pcm {
            rate: audio::RATE,
            samples: dataset::resample(&said.samples, said.rate, audio::RATE),
        })
    }

}

impl VoiceSource for CloneVoice {
    fn say(&mut self, req: &Request) -> Result<Pcm, VoiceError> {
        self.take(req, &|_| {})
    }

    fn ready(&mut self) -> Result<(), VoiceError> {
        if self.launcher.says(self.backend) {
            Ok(())
        } else {
            Err(VoiceError::Setup(format!(
                "the local voice model ({}) is not installed",
                self.backend.id()
            )))
        }
    }

    fn name(&self) -> &'static str {
        "local clone"
    }
}
