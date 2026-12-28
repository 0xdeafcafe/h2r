//! Who can say a line that was never recorded: the [`Maker`] trait, the one
//! thing the Voice screen and `voice.*` ask for a take, for how a voice
//! stands and for the training of one (docs/apps/studio/design/voice.md,
//! "Who makes a take"). Two answer it: this Mac ([`super::clone::CloneVoice`],
//! over whatever [`super::sidecar::Launcher`] there is) and Fish Audio
//! ([`Service`], for the announcer alone). A model that runs in the process
//! plugs in as a third, or behind the launcher.
//!
//! A maker that cannot do a thing says why in a sentence. It never answers
//! with something else.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, TryLockError};

use super::sidecar::{Progress, Stopper};
use super::{Pcm, Request, VoiceError, VoiceSource};

/// The least minutes of speech with words a voice is learnt from.
pub const NEEDS_MINUTES: f64 = 10.0;

/// The voice Fish Audio says here.
pub const SERVICE_VOICE: &str = "announcer";

/// How a voice stands with a maker.
#[derive(Clone, Debug, PartialEq)]
pub struct Standing {
    /// It can say a new line now, or why not.
    pub say: Result<(), String>,
    /// It can be taught the voice, or why not. How much speech there is to
    /// learn from is not asked here: [`Standing::needs_minutes`] says what
    /// it takes.
    pub train: Result<(), String>,
    pub needs_minutes: f64,
    /// What it has learnt of the voice, in words: `2000 steps on 11.2 minutes`.
    pub learnt: Option<String>,
}

/// What a voice says along the way while it is taught.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hear {
    /// A file with a line of words for each take.
    pub words: PathBuf,
    /// After how many steps each time.
    pub every: u64,
    /// The line it copies, by part of its path.
    pub like: Option<String>,
}

/// What a voice is taught from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lesson {
    pub voice: String,
    /// The lines, one JSON object a line with `path` and `text`
    /// ([`super::dataset::write_manifest`]).
    pub manifest: PathBuf,
    /// Where what is learnt goes.
    pub out: PathBuf,
    /// How long it learns; the maker's own length when `None`.
    pub steps: Option<u64>,
    pub hear: Option<Hear>,
}

/// What was learnt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Learnt {
    pub weights: PathBuf,
    pub steps: Option<u64>,
}

/// Given what ends the work at once, as soon as there is work to end.
pub type StopWith<'a> = &'a dyn Fn(Option<Stopper>);

/// Makes takes in a voice.
pub trait Maker: Send + Sync {
    fn id(&self) -> &'static str;
    /// Its name, as the screen says it.
    fn name(&self) -> &'static str;
    /// Nothing it is given leaves this Mac.
    fn stays(&self) -> bool;
    /// How `voice` stands with it. Quick: it asks no model and no service.
    fn standing(&self, voice: &str) -> Standing;
    /// Says `ask` once. It takes as long as it takes, so it is called off
    /// the window's thread.
    fn take(&self, ask: &Request, stop_with: StopWith<'_>) -> Result<Pcm, VoiceError>;
    /// Learns a voice.
    fn train(&self, lesson: &Lesson, on: &mut dyn FnMut(&Progress), stop_with: StopWith<'_>) -> Result<Learnt, VoiceError>;
}

/// The service that says the announcer: a [`VoiceSource`] a take on another
/// thread can use too.
#[derive(Clone)]
pub struct Service(Arc<Mutex<Box<dyn VoiceSource + Send>>>);

impl Service {
    pub fn new(source: Box<dyn VoiceSource + Send>) -> Self {
        Self(Arc::new(Mutex::new(source)))
    }

    fn with<T>(&self, f: impl FnOnce(&mut dyn VoiceSource) -> T) -> T {
        let mut source = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut **source)
    }
}

impl VoiceSource for Service {
    fn say(&mut self, req: &Request) -> Result<Pcm, VoiceError> {
        self.with(|s| s.say(req))
    }

    fn ready(&mut self) -> Result<(), VoiceError> {
        self.with(|s| s.ready())
    }

    fn name(&self) -> &'static str {
        self.with(|s| s.name())
    }
}

impl Maker for Service {
    fn id(&self) -> &'static str {
        "fish"
    }

    fn name(&self) -> &'static str {
        "Fish Audio"
    }

    fn stays(&self) -> bool {
        false
    }

    fn standing(&self, voice: &str) -> Standing {
        let say = if voice != SERVICE_VOICE {
            Err("Fish Audio says the announcer here, and nobody else".to_owned())
        } else {
            match self.0.try_lock() {
                Ok(mut source) => source.ready().map_err(|e| e.readable()),
                Err(TryLockError::Poisoned(e)) => e.into_inner().ready().map_err(|e| e.readable()),
                // It is saying a line, so it can.
                Err(TryLockError::WouldBlock) => Ok(()),
            }
        };
        Standing {
            say,
            train: Err("Fish Audio has its own voice for the announcer. It learns none from here".to_owned()),
            needs_minutes: 0.0,
            learnt: None,
        }
    }

    fn take(&self, ask: &Request, _stop_with: StopWith<'_>) -> Result<Pcm, VoiceError> {
        self.with(|s| s.say(ask))
    }

    fn train(&self, lesson: &Lesson, _on: &mut dyn FnMut(&Progress), _stop_with: StopWith<'_>) -> Result<Learnt, VoiceError> {
        Err(VoiceError::Setup(self.standing(&lesson.voice).train.err().unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::fake::Fake;

    #[test]
    fn the_service_says_the_announcer_alone_and_learns_nobody() {
        let service = Service::new(Box::new(Fake::default()));
        assert_eq!(service.standing(SERVICE_VOICE).say, Ok(()));
        let why = service.standing("cortana").say.unwrap_err();
        assert!(why.contains("announcer"), "{why}");
        let lesson = Lesson { voice: SERVICE_VOICE.into(), manifest: PathBuf::new(), out: PathBuf::new(), steps: None, hear: None };
        let refused = service.train(&lesson, &mut |_| {}, &|_| {}).unwrap_err();
        assert!(matches!(&refused, VoiceError::Setup(w) if w.contains("learns none")), "{refused:?}");
        assert!(!service.stays());
    }

    #[test]
    fn a_service_with_no_key_says_how_to_add_one() {
        let service = Service::new(Box::new(Fake { no_key: true, ..Fake::default() }));
        let why = service.standing(SERVICE_VOICE).say.unwrap_err();
        assert_eq!(why, VoiceError::NoKey.readable());
    }
}
