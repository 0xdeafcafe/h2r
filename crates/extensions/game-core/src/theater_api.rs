//! What the game's core knows of Theater: a film session's four questions,
//! the autorecord request, and opaque handles for the pieces a host builds
//! and boot hands to Theater (`run_opts::Host`).
//!
//! `theater` implements [`FilmSession`] for its `Session`; `run_plan`,
//! `bot_glue` and `run_opts` name only this module. A host wraps its
//! concrete `Media`, `HostView` and `Theater` in a [`Handle`]; boot, which
//! names Theater, takes them back out with [`Handle::into_inner`].

use std::any::Any;
use std::sync::Arc;

use crate::telemetry::FilmObserver;

/// What the host asked for before boot (`Host::film_auto`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Request {
    /// Not a player session (`h2 run`, `h2 serve`, hosts, sims, Theater).
    #[default]
    Off,
    /// A player session with no explicit destination.
    On,
    /// A player session that must not record; the reason is logged once.
    Skip(&'static str),
}

/// The film session (recording or replay) as the registration plan, the
/// telemetry install and the bot install see it.
pub trait FilmSession: Send + Sync {
    /// A player session's default recording, or the replay of one: the
    /// player features run as they did in the recorded session. Otherwise a
    /// film turns them off on both sides.
    fn player_features(&self) -> bool;
    /// The original wire admission plan for this isolated recording or replay.
    fn uses_replication_admission(&self) -> bool;
    /// The telemetry hooks the film's header records.
    fn telemetry_plan(&self) -> live_proto::film::TelemetryHooks;
    /// The observer that writes the unified track while recording.
    fn film_observer(self: Arc<Self>) -> Option<Box<dyn FilmObserver>>;
}

/// The offline clip sink's PCM tap, as the audio output sees it.
pub trait ClipAudio: Send + Sync {
    fn audio(&self, pcm: &[f32]);
    /// The concrete capture, for the session it attaches to.
    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync>;
}

/// A host-built value of a Theater type, carried through `Host` unnamed.
pub struct Handle(Box<dyn Any + Send>);

impl Handle {
    pub fn new<T: Any + Send>(value: T) -> Self {
        Self(Box::new(value))
    }

    /// The value, which must be a `T`: a handle is filled and emptied by
    /// the one host and boot pair that agree on its type.
    pub fn into_inner<T: Any>(self) -> T {
        match self.0.downcast::<T>() {
            Ok(value) => *value,
            Err(_) => panic!("theater handle does not hold a {}", std::any::type_name::<T>()),
        }
    }

    pub fn get<T: Any>(&self) -> &T {
        self.0
            .downcast_ref::<T>()
            .unwrap_or_else(|| panic!("theater handle does not hold a {}", std::any::type_name::<T>()))
    }
}

/// The desktop Theater controller and the film library opener a host
/// supplies, both unnamed.
pub struct LibraryHost {
    pub theater: Handle,
    pub open: Handle,
}

impl LibraryHost {
    pub fn new<T: Any + Send, O: Any + Send>(theater: T, open: O) -> Self {
        Self { theater: Handle::new(theater), open: Handle::new(open) }
    }

    pub fn into_parts<T: Any, O: Any>(self) -> (T, O) {
        (self.theater.into_inner(), self.open.into_inner())
    }
}
