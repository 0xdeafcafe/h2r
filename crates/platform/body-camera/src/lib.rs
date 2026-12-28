//! Local camera and video input for markerless motion capture.

use std::path::PathBuf;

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

pub fn cameras() -> Vec<CameraInfo> {
    Vec::new()
}

pub struct Session {
    _private: (),
}

impl Session {
    pub fn start(_source: From) -> Result<Self> {
        Err("Body capture is unavailable on this system.".into())
    }

    pub fn next(&self) -> Option<Event> {
        None
    }

    pub fn stop(&self) {}
}
