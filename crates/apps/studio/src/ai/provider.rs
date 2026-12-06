//! The provider trait and the request, cost and output types.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

use super::AiError;
use super::keys::KeyStore;

/// What a provider makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    Speech,
    Sfx,
    Model,
    Upscale,
    Remesh,
}

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Image,
        Kind::Speech,
        Kind::Sfx,
        Kind::Model,
        Kind::Upscale,
        Kind::Remesh,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Image => "image",
            Kind::Speech => "speech",
            Kind::Sfx => "sfx",
            Kind::Model => "model",
            Kind::Upscale => "upscale",
            Kind::Remesh => "remesh",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == s)
    }
}

/// Where a provider runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Privacy {
    /// On this machine; nothing leaves it.
    Local,
    /// A web service: the prompt and the inputs leave.
    Cloud,
}

impl Privacy {
    pub fn name(self) -> &'static str {
        match self {
            Privacy::Local => "local",
            Privacy::Cloud => "cloud",
        }
    }
}

/// Where an input file came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Made by a provider.
    Generated,
    /// The user's own file.
    User,
    /// Taken from the user's disc.
    Disc,
}

impl Origin {
    pub fn name(self) -> &'static str {
        match self {
            Origin::Generated => "generated",
            Origin::User => "user",
            Origin::Disc => "disc",
        }
    }

    pub fn parse(s: &str) -> Option<Origin> {
        [Origin::Generated, Origin::User, Origin::Disc]
            .into_iter()
            .find(|o| o.name() == s)
    }
}

/// What an input file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    /// Pixels: a picture or a render.
    Pixels,
    Audio,
    Other,
}

impl Media {
    pub fn name(self) -> &'static str {
        match self {
            Media::Pixels => "pixels",
            Media::Audio => "audio",
            Media::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<Media> {
        [Media::Pixels, Media::Audio, Media::Other]
            .into_iter()
            .find(|m| m.name() == s)
    }
}

/// One input file of a request.
#[derive(Clone, Debug)]
pub struct Input {
    pub path: PathBuf,
    pub origin: Origin,
    pub media: Media,
}

/// One generation.
#[derive(Clone, Debug)]
pub struct Request {
    pub kind: Kind,
    /// The provider's id.
    pub provider: String,
    /// The provider's model; its default when `None`.
    pub model: Option<String>,
    pub prompt: String,
    /// Provider-specific parameters (size, count, voice, quality).
    pub params: Value,
    pub inputs: Vec<Input>,
    pub seed: Option<u64>,
    /// The job this one edits or varies.
    pub parent: Option<u64>,
    /// The request uses a cloned voice's reference clips or weights.
    pub voice_clone: bool,
    /// The reference brief that steers it (`reference.brief`;
    /// docs/apps/studio/visual-bible.md, "For AI asset tools"): its text
    /// opens the prompt, and no input of origin disc may go with it.
    pub brief: Option<reference_kit::brief::Stamp>,
}

impl Request {
    pub fn new(kind: Kind, provider: &str, prompt: &str) -> Request {
        Request {
            kind,
            provider: provider.to_owned(),
            model: None,
            prompt: prompt.to_owned(),
            params: Value::Object(Default::default()),
            inputs: Vec::new(),
            seed: None,
            parent: None,
            voice_clone: false,
            brief: None,
        }
    }
}

/// An estimate before a run.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cost {
    pub usd: f64,
    pub seconds: f64,
}

/// What a run made.
#[derive(Clone, Debug, Default)]
pub struct Output {
    /// File names inside [`Ctx::dir`].
    pub files: Vec<String>,
    pub model: String,
    pub version: String,
    pub revised_prompt: Option<String>,
    /// The actual cost where the service reports it.
    pub usd: Option<f64>,
    pub licence: Option<String>,
}

/// What a run is given: a directory to write into, the keys, progress and
/// the cancel flag.
pub struct Ctx {
    pub dir: PathBuf,
    pub keys: Arc<dyn KeyStore>,
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) sink: Arc<dyn Fn(f32, &str) + Send + Sync>,
}

impl Ctx {
    /// Reports progress, 0 to 1, with a short note.
    pub fn progress(&self, fraction: f32, note: &str) {
        (self.sink)(fraction.clamp(0.0, 1.0), note);
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// `Err(Cancelled)` once the job is cancelled: call it between steps.
    pub fn check(&self) -> Result<(), AiError> {
        if self.cancelled() {
            Err(AiError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// A generator.
pub trait Provider: Send + Sync {
    fn id(&self) -> &str;
    fn kinds(&self) -> &[Kind];
    fn privacy(&self) -> Privacy;
    /// The Keychain service its key is in, for a cloud provider.
    fn key_service(&self) -> Option<&str> {
        None
    }
    /// The model a request without one uses.
    fn default_model(&self) -> &str {
        "default"
    }
    fn estimate(&self, req: &Request) -> Cost;
    /// Makes the output into `ctx.dir`. Checks `ctx` between steps and
    /// returns [`AiError::Cancelled`] when asked to stop.
    fn run(&self, req: &Request, ctx: &Ctx) -> Result<Output, AiError>;
}
