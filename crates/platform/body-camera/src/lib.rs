//! Local camera and video input for markerless motion capture.

use std::path::PathBuf;

#[cfg(target_os = "macos")]
mod mac;
pub mod page;
#[cfg(target_os = "macos")]
mod queue;

// What has the cameras: `Held` is a session of it.
#[cfg(target_os = "macos")]
use mac as source;
#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
use none as source;
#[cfg(target_arch = "wasm32")]
use page as source;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CameraInfo {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum From {
    Camera(String),
    File(PathBuf),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 rows, starting at the top left.
    pub rgba: Vec<u8>,
}

/// A video sample with no usable pose.
#[derive(Clone, Debug, PartialEq)]
pub struct Untracked {
    pub time: f64,
    pub picture: Picture,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Frame {
        frame: mocap::Frame,
        picture: Picture,
    },
    NobodyThere,
    Ended,
    Refused(String),
}

/// List the cameras without opening them or asking for access.
pub fn cameras() -> Vec<CameraInfo> {
    source::cameras()
}

pub struct Session {
    held: source::Held,
}

impl Session {
    /// Start a video or camera worker. Source errors that occur after the
    /// worker starts arrive as `Event::Refused`.
    pub fn start(source: From) -> Result<Self> {
        source::start(source).map(|held| Self { held })
    }

    /// Take the next event if one is ready. Camera results can be replaced
    /// by fresher ones while file results are kept in order.
    pub fn next(&self) -> Option<Event> {
        self.held.next()
    }

    /// Take the timestamp and preview paired with the last `NobodyThere`.
    /// Read it before calling `next` again.
    pub fn take_untracked(&self) -> Option<Untracked> {
        self.held.take_untracked()
    }

    /// Vision's most recently delivered height estimate, in metres.
    pub fn body_height(&self) -> Option<f32> {
        self.held.body_height()
    }

    /// Signal the worker to stop and release the source.
    pub fn stop(&self) {
        self.held.stop();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

pub mod face;

/// A system nothing here reads a camera of.
#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
mod none {
    use crate::{CameraInfo, Event, From, Result, Untracked};

    pub enum Held {}

    pub fn cameras() -> Vec<CameraInfo> {
        Vec::new()
    }

    pub fn start(_: From) -> Result<Held> {
        Err("Body capture needs macOS 14 or later and Apple Vision.".into())
    }

    impl Held {
        pub fn next(&self) -> Option<Event> {
            match *self {}
        }

        pub fn take_untracked(&self) -> Option<Untracked> {
            match *self {}
        }

        pub fn body_height(&self) -> Option<f32> {
            match *self {}
        }

        pub fn stop(&self) {
            match *self {}
        }
    }
}
