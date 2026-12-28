//! Face capture with a newest-picture live stream and a lossless audio queue.

use mocap::face::{Audio, Observation};

use crate::{CameraInfo, From, Picture, Result};

#[derive(Debug)]
pub enum Event {
    Frame {
        observation: Observation,
        picture: Picture,
    },
    Audio(Audio),
    Ended,
    Refused(String),
}

/// List cameras without requesting permission or opening a device.
pub fn cameras() -> Vec<CameraInfo> {
    #[cfg(target_os = "macos")]
    return crate::mac::face::cameras();
    #[cfg(not(target_os = "macos"))]
    Vec::new()
}

pub fn supported() -> bool {
    #[cfg(target_os = "macos")]
    return crate::mac::face::supported();
    #[cfg(not(target_os = "macos"))]
    false
}

/// Name of the default audio device, without opening it.
pub fn microphone() -> Option<String> {
    #[cfg(target_os = "macos")]
    return crate::mac::face::microphone();
    #[cfg(not(target_os = "macos"))]
    None
}

pub struct Session {
    #[cfg(target_os = "macos")]
    pub(crate) queue: std::sync::Arc<Queue>,
}

impl Session {
    /// Start capture only in response to a person's recording action.
    /// A camera take opens the Mac's default microphone. A file uses its
    /// first audio track, when present.
    pub fn start(source: From) -> Result<Self> {
        #[cfg(target_os = "macos")]
        return crate::mac::face::start(source);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = source;
            Err("Face capture needs macOS 12 or later and Apple Vision.".into())
        }
    }

    pub fn next(&self) -> Option<Event> {
        #[cfg(target_os = "macos")]
        return self.queue.next();
        #[cfg(not(target_os = "macos"))]
        None
    }

    /// Stop the source, preserving events the worker already delivered.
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

#[cfg(target_os = "macos")]
use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex},
};

#[cfg(target_os = "macos")]
#[derive(Default)]
struct State {
    events: VecDeque<Event>,
    newest: Option<Event>,
    closed: bool,
    failure: Option<String>,
    permission: Option<bool>,
}

#[cfg(target_os = "macos")]
pub(crate) struct Queue {
    live: bool,
    state: Mutex<State>,
    changed: Condvar,
}

#[cfg(target_os = "macos")]
impl Queue {
    pub fn new(live: bool) -> Self {
        Self {
            live,
            state: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    pub fn publish(&self, event: Event) -> bool {
        let mut state = self.state.lock().unwrap();
        if !self.live {
            state = self
                .changed
                .wait_while(state, |s| !s.closed && s.events.len() >= 4)
                .unwrap();
        }
        if state.closed {
            return false;
        }
        if self.live && matches!(event, Event::Frame { .. }) {
            state.newest = Some(event);
        } else if self.live && state.events.len() >= 1024 {
            state.closed = true;
            state.failure = Some(
                "Face capture stopped because the recorded audio was not read in time.".into(),
            );
            self.changed.notify_all();
            return false;
        } else {
            state.events.push_back(event);
        }
        true
    }

    pub fn next(&self) -> Option<Event> {
        let mut state = self.state.lock().unwrap();
        let event = state.newest.take().or_else(|| state.events.pop_front());
        self.changed.notify_all();
        event
    }

    pub fn finish(&self, result: Result<()>) {
        let mut state = self.state.lock().unwrap();
        state.closed = true;
        let failure = state.failure.take().or_else(|| result.err());
        state
            .events
            .push_back(failure.map_or(Event::Ended, Event::Refused));
        self.changed.notify_all();
    }

    pub fn stop(&self) {
        self.state.lock().unwrap().closed = true;
        self.changed.notify_all();
    }

    pub fn fail(&self, why: String) {
        let mut state = self.state.lock().unwrap();
        if !state.closed {
            state.failure = Some(why);
            state.closed = true;
            self.changed.notify_all();
        }
    }

    pub fn closed(&self) -> bool {
        self.state.lock().unwrap().closed
    }

    pub fn wait_to_stop(&self) {
        drop(
            self.changed
                .wait_while(self.state.lock().unwrap(), |s| !s.closed)
                .unwrap(),
        );
    }

    pub fn permission(&self, answer: bool) {
        self.state.lock().unwrap().permission = Some(answer);
        self.changed.notify_all();
    }

    pub fn wait_for_permission(&self) -> Option<bool> {
        let mut state = self
            .changed
            .wait_while(self.state.lock().unwrap(), |s| {
                !s.closed && s.permission.is_none()
            })
            .unwrap();
        let answer = state.permission.take();
        if state.closed { None } else { answer }
    }
}
