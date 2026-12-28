//! What runs on this computer for the voices, behind the [`Sidecar`] trait:
//! speech to text by whisper.cpp (its `whisper-cli` binary, run as a
//! process), and our own voice model, which says lines and is taught voices
//! ([`super::f5`]). docs/apps/studio/voice-cloning.md, "The sidecar".
//!
//! **Ops.** `hello` (which engine and model), `prepare` (nothing to fetch
//! here: the weights come with [`Launcher::install`]) and `transcribe`
//! (`{files, language}`: each WAV's text) are whisper.cpp's. `say` and
//! `train` are the voice model's, which [`Launcher::launch_speaker`] starts.
//!
//! **Where things are.** `<caches>/voice-clone/whisper/` holds the ggml
//! model (`ggml-large-v3-turbo-q5_0.bin`), its install log and the
//! 16 kHz scratch clips, and `f5-base/` the voice our own model starts from
//! ([`Launcher::fetch_base`]). Install checks for `whisper-cli` (`brew install
//! whisper-cpp`; or `H2_WHISPER_CLI` names it) and downloads the model once
//! with `curl`; a transcription never touches the network, and no audio is
//! ever sent anywhere.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use content_hash::Sha256;
use serde_json::{Value, json};

use super::maker::StopWith;
use super::{VoiceError, audio, f5};

/// Where the model is downloaded from, once, by `curl`.
pub const MODEL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin";

/// The model's file name under the install directory.
pub const MODEL_FILE: &str = "ggml-large-v3-turbo-q5_0.bin";

/// The environment variable that names the `whisper-cli` binary (default:
/// `whisper-cli` on the `PATH` or where Homebrew puts it).
pub const CLI_ENV: &str = "H2_WHISPER_CLI";

/// Why this computer says nothing new: the voice program is not here.
pub fn no_model() -> &'static str {
    host_shell::words::fixed("No voice that runs on this Mac can say new lines yet")
}

/// Why it says nothing new until the voice it starts from was fetched.
pub fn no_base() -> &'static str {
    host_shell::words::fixed("This Mac needs a voice to start from. Teach fetches it")
}

/// The sample rate whisper.cpp reads.
const WHISPER_RATE: u32 = 16_000;

/// The voice models a call may name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    /// F5-TTS v1 Base, in our own `voice-f5`: it copies a voice from one
    /// line, and is taught one.
    #[default]
    F5,
}

impl Backend {
    pub const ALL: [Backend; 1] = [Backend::F5];

    pub fn id(self) -> &'static str {
        match self {
            Backend::F5 => "f5",
        }
    }

    pub fn parse(s: &str) -> Result<Backend, VoiceError> {
        Backend::ALL
            .into_iter()
            .find(|b| b.id() == s)
            .ok_or_else(|| VoiceError::Invalid(format!("backend: f5, not {s:?}")))
    }
}

/// How far a long step is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub stage: String,
    pub done: u64,
    pub total: u64,
    pub text: Option<String>,
}

impl Progress {
    pub fn new(stage: &str, done: u64, total: u64) -> Progress {
        Progress {
            stage: stage.to_owned(),
            done,
            total,
            text: None,
        }
    }
}

/// Kills a running sidecar from another thread: a job's cancel.
pub type Stopper = Box<dyn Fn() + Send + Sync>;

/// A running sidecar.
pub trait Sidecar: Send {
    /// Runs `op` and waits for its answer, passing on its progress.
    fn call(
        &mut self,
        op: &str,
        params: Value,
        progress: &mut dyn FnMut(&Progress),
    ) -> Result<Value, VoiceError>;

    /// What kills it while a call waits, so the call ends at once (a
    /// cancelled fine-tune). `None`: it cannot be stopped that way.
    fn stopper(&self) -> Option<Stopper> {
        None
    }
}

/// Installs and starts sidecars.
pub trait Launcher: Send + Sync {
    /// Whether `backend` is installed (the tool and the weights).
    fn installed(&self, backend: Backend) -> bool;
    /// Whether what it starts can say a line and be taught a voice, or why
    /// not: asked before anything is installed for it. Hearing words is not
    /// part of this.
    fn speaks(&self, backend: Backend) -> Result<(), VoiceError> {
        let _ = backend;
        Ok(())
    }
    /// Whether it could be taught a voice, once the one it starts from is
    /// fetched, or why not.
    fn teaches(&self, backend: Backend) -> Result<(), VoiceError> {
        self.speaks(backend)
    }
    /// Whether all that says a line is installed.
    fn says(&self, backend: Backend) -> bool {
        self.installed(backend)
    }
    /// Starts what says lines and is taught voices.
    fn launch_speaker(&self, backend: Backend) -> Result<Box<dyn Sidecar>, VoiceError> {
        self.launch(backend)
    }
    /// The voice the model starts from has to be fetched first.
    fn needs_base(&self) -> bool {
        false
    }
    /// Fetches it: a long step, run on a job's thread.
    fn fetch_base(&self, progress: &mut dyn FnMut(&Progress), stop_with: StopWith<'_>) -> Result<(), VoiceError> {
        let _ = (progress, stop_with);
        Ok(())
    }
    /// Installs `backend`: the long step, run on a job's thread.
    fn install(
        &self,
        backend: Backend,
        progress: &mut dyn FnMut(&Progress),
    ) -> Result<(), VoiceError>;
    /// Starts `backend`'s sidecar, network off.
    fn launch(&self, backend: Backend) -> Result<Box<dyn Sidecar>, VoiceError>;
    /// Where it lives, for status.
    fn dir(&self, backend: Backend) -> PathBuf;
}

/// The stamp of what an install was made from: the model it holds. A new
/// Studio with another model reinstalls.
pub fn stamp(_backend: Backend) -> String {
    Sha256::of(format!("{MODEL_URL}\0{MODEL_FILE}").as_bytes()).to_string()
}

/// The last `n` lines of `path`, for an error.
fn tail(path: &Path, n: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// An executable named `name` on the `PATH`, or in the places Homebrew puts
/// one.
fn which(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    host_shell::program::find(name, &dirs, Path::is_file)
}

/// Studio's launcher: whisper.cpp and its model under `<caches>/voice-clone`.
#[derive(Clone, Debug)]
pub struct Managed {
    root: PathBuf,
    /// A `whisper-cli` to use instead of looking for one (tests).
    tool: Option<PathBuf>,
    /// A `voice-f5` to use instead of the one beside Studio (tests).
    speaker: Option<PathBuf>,
}

impl Default for Managed {
    fn default() -> Self {
        Managed::new(agent_proto::cache_dir().join("voice-clone"))
    }
}

impl Managed {
    pub fn new(root: PathBuf) -> Managed {
        Managed { root, tool: None, speaker: None }
    }

    /// The same launcher using `tool` as `whisper-cli`.
    pub fn with_tool(mut self, tool: PathBuf) -> Managed {
        self.tool = Some(tool);
        self
    }

    /// The same launcher using `speaker` as `voice-f5`.
    pub fn with_speaker(mut self, speaker: PathBuf) -> Managed {
        self.speaker = Some(speaker);
        self
    }

    fn speaker(&self) -> Option<PathBuf> {
        self.speaker.clone().or_else(f5::beside)
    }

    /// The voice our own model starts from.
    fn base(&self) -> PathBuf {
        self.root.join("f5-base")
    }

    /// `whisper-cli`: the one given, `H2_WHISPER_CLI`, or the one on the path.
    fn cli(&self) -> Option<PathBuf> {
        if let Some(t) = &self.tool {
            return Some(t.clone());
        }
        if let Some(p) = std::env::var_os(CLI_ENV).filter(|s| !s.is_empty()) {
            return Some(PathBuf::from(p));
        }
        which("whisper-cli")
    }

    fn home(&self, _b: Backend) -> PathBuf {
        self.root.join("whisper")
    }

    fn model(&self, b: Backend) -> PathBuf {
        self.home(b).join(MODEL_FILE)
    }
}

impl Launcher for Managed {
    fn installed(&self, b: Backend) -> bool {
        let Ok(bytes) = std::fs::read(self.home(b).join("installed.json")) else {
            return false;
        };
        let v: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        self.cli().is_some()
            && self.model(b).is_file()
            && v["stamp"].as_str() == Some(stamp(b).as_str())
    }

    fn speaks(&self, b: Backend) -> Result<(), VoiceError> {
        self.teaches(b)?;
        if self.needs_base() { Err(VoiceError::Setup(no_base().into())) } else { Ok(()) }
    }

    fn teaches(&self, _b: Backend) -> Result<(), VoiceError> {
        self.speaker().map(drop).ok_or_else(|| VoiceError::Setup(no_model().into()))
    }

    fn says(&self, b: Backend) -> bool {
        self.speaks(b).is_ok()
    }

    fn launch_speaker(&self, b: Backend) -> Result<Box<dyn Sidecar>, VoiceError> {
        self.speaks(b)?;
        let program = self.speaker().ok_or_else(|| VoiceError::Setup(no_model().into()))?;
        Ok(Box::new(f5::F5::new(program, self.base())))
    }

    fn needs_base(&self) -> bool {
        !f5::base_there(&self.base())
    }

    fn fetch_base(&self, progress: &mut dyn FnMut(&Progress), stop_with: StopWith<'_>) -> Result<(), VoiceError> {
        f5::fetch(&self.base(), progress, stop_with)
    }

    fn install(&self, b: Backend, progress: &mut dyn FnMut(&Progress)) -> Result<(), VoiceError> {
        let home = self.home(b);
        let io = |p: &Path, e: std::io::Error| VoiceError::Io(format!("{}: {e}", p.display()));
        std::fs::create_dir_all(&home).map_err(|e| io(&home, e))?;
        let _ = std::fs::remove_file(home.join("installed.json"));

        // 1. The tool.
        progress(&Progress::new("tool", 0, 2));
        let cli = self.cli().ok_or_else(|| {
            VoiceError::Setup(format!(
                "writing down what is said needs whisper.cpp's whisper-cli: `brew install whisper-cpp`, or set {CLI_ENV} to it"
            ))
        })?;
        let model = self.model(b);

        // 2. The weights, downloaded once, into a part file renamed when whole.
        progress(&Progress::new("weights", 1, 2));
        if !model.is_file() {
            let part = home.join(format!("{MODEL_FILE}.part"));
            let log = home.join("install-weights.log");
            let err = File::create(&log).map_err(|e| io(&log, e))?;
            let status = Command::new("curl")
                .args([
                    "--location",
                    "--fail",
                    "--silent",
                    "--show-error",
                    "--output",
                ])
                .arg(&part)
                .arg(MODEL_URL)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::from(err))
                .status()
                .map_err(|e| VoiceError::Setup(format!("weights: could not start curl: {e}")))?;
            if !status.success() {
                let _ = std::fs::remove_file(&part);
                return Err(VoiceError::Setup(format!(
                    "weights failed ({status}); {}:\n{}",
                    log.display(),
                    tail(&log, 12)
                )));
            }
            std::fs::rename(&part, &model).map_err(|e| io(&model, e))?;
        }

        let done = json!({"stamp": stamp(b), "backend": b.id(), "cli": cli.display().to_string()});
        let at = home.join("installed.json");
        std::fs::write(&at, done.to_string()).map_err(|e| io(&at, e))?;
        progress(&Progress::new("installed", 2, 2));
        Ok(())
    }

    fn launch(&self, b: Backend) -> Result<Box<dyn Sidecar>, VoiceError> {
        if !self.installed(b) {
            return Err(VoiceError::Setup(format!(
                "what this computer listens with is not installed (for {})",
                b.id()
            )));
        }
        let cli = self.cli().expect("installed means a tool");
        Ok(Box::new(Whisper {
            backend: b,
            cli,
            model: self.model(b),
            scratch: self.home(b).join("scratch"),
            next: 0,
        }))
    }

    fn dir(&self, b: Backend) -> PathBuf {
        self.home(b)
    }
}

/// The sidecar: `whisper-cli` run once per clip.
pub struct Whisper {
    backend: Backend,
    cli: PathBuf,
    model: PathBuf,
    scratch: PathBuf,
    next: u64,
}

/// `samples` at `rate` as 16 kHz mono, by linear interpolation.
pub fn resample(samples: &[i16], rate: u32, to: u32) -> Vec<i16> {
    if rate == to || samples.is_empty() {
        return samples.to_vec();
    }
    let n = (samples.len() as f64 * f64::from(to) / f64::from(rate)).round() as usize;
    let step = f64::from(rate) / f64::from(to);
    (0..n)
        .map(|i| {
            let at = i as f64 * step;
            let a = (at as usize).min(samples.len() - 1);
            let b = (a + 1).min(samples.len() - 1);
            let f = at - a as f64;
            (f64::from(samples[a]) * (1.0 - f) + f64::from(samples[b]) * f).round() as i16
        })
        .collect()
}

impl Whisper {
    /// One clip's text.
    fn transcribe_one(&mut self, file: &str, language: &str) -> Result<String, VoiceError> {
        let bytes = std::fs::read(file).map_err(|e| VoiceError::Io(format!("{file}: {e}")))?;
        let pcm = audio::read_wav(&bytes)?;
        let clip = audio::write_wav(
            &resample(&pcm.samples, pcm.rate, WHISPER_RATE),
            WHISPER_RATE,
        );
        std::fs::create_dir_all(&self.scratch)
            .map_err(|e| VoiceError::Io(format!("{}: {e}", self.scratch.display())))?;
        self.next += 1;
        let tmp = self
            .scratch
            .join(format!("{}-{}.wav", std::process::id(), self.next));
        std::fs::write(&tmp, clip)
            .map_err(|e| VoiceError::Io(format!("{}: {e}", tmp.display())))?;
        let out = Command::new(&self.cli)
            .arg("--model")
            .arg(&self.model)
            .arg("--file")
            .arg(&tmp)
            .args(["--language", language, "--no-timestamps", "--no-prints"])
            .stdin(Stdio::null())
            .output();
        let _ = std::fs::remove_file(&tmp);
        let out = out.map_err(|e| VoiceError::Model(format!("whisper-cli did not start: {e}")))?;
        if !out.status.success() {
            return Err(VoiceError::Model(format!(
                "whisper-cli failed ({}): {}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
                    .lines()
                    .last()
                    .unwrap_or("no message")
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" "))
    }
}

impl Sidecar for Whisper {
    fn call(
        &mut self,
        op: &str,
        params: Value,
        progress: &mut dyn FnMut(&Progress),
    ) -> Result<Value, VoiceError> {
        match op {
            "hello" => Ok(json!({
                "backend": self.backend.id(),
                "engine": "whisper.cpp",
                "whisper-cli": self.cli.display().to_string(),
                "model": MODEL_FILE,
            })),
            "prepare" => Ok(json!({"weights": [MODEL_FILE]})),
            "transcribe" => {
                let files: Vec<&str> = params["files"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let language = params["language"]
                    .as_str()
                    .filter(|l| !l.is_empty())
                    .unwrap_or("en");
                let mut texts = Vec::new();
                for (i, f) in files.iter().enumerate() {
                    let text = self.transcribe_one(f, language)?;
                    texts.push(json!({"path": f, "text": text}));
                    progress(&Progress::new(
                        "transcribe",
                        i as u64 + 1,
                        files.len() as u64,
                    ));
                }
                Ok(json!({"texts": texts}))
            }
            other => Err(VoiceError::Model(format!("no op {other:?}"))),
        }
    }

    /// None: whisper-cli runs once per batch, so a cancel lands between
    /// batches.
    fn stopper(&self) -> Option<Stopper> {
        None
    }
}
