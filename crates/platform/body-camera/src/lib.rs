//! Local camera and video input for markerless motion capture.

use std::path::PathBuf;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
mod queue;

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
    #[cfg(target_os = "macos")]
    return mac::cameras();
    #[cfg(not(target_os = "macos"))]
    Vec::new()
}

pub struct Session {
    #[cfg(target_os = "macos")]
    queue: std::sync::Arc<queue::Queue>,
}

impl Session {
    /// Start a video or camera worker. Source errors that occur after the
    /// worker starts arrive as `Event::Refused`.
    pub fn start(source: From) -> Result<Self> {
        #[cfg(target_os = "macos")]
        return mac::start(source).map(|queue| Self { queue });
        #[cfg(not(target_os = "macos"))]
        {
            let _ = source;
            Err("Body capture needs macOS 14 or later and Apple Vision.".into())
        }
    }

    /// Take the next event if one is ready. Camera results can be replaced
    /// by fresher ones while file results are kept in order.
    pub fn next(&self) -> Option<Event> {
        #[cfg(target_os = "macos")]
        return self.queue.next();
        #[cfg(not(target_os = "macos"))]
        None
    }

    /// Take the timestamp and preview paired with the last `NobodyThere`.
    /// Read it before calling `next` again.
    pub fn take_untracked(&self) -> Option<Untracked> {
        #[cfg(target_os = "macos")]
        return self.queue.take_untracked();
        #[cfg(not(target_os = "macos"))]
        None
    }

    /// Vision's most recently delivered height estimate, in metres.
    pub fn body_height(&self) -> Option<f32> {
        #[cfg(target_os = "macos")]
        return self.queue.body_height();
        #[cfg(not(target_os = "macos"))]
        None
    }

    /// Signal the worker to stop and release the source.
    pub fn stop(&self) {
        #[cfg(target_os = "macos")]
        self.queue.stop();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

pub mod face;
