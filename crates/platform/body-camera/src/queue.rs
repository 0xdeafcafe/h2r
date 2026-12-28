use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};

use crate::{Event, Untracked};

const FILE_QUEUE_SIZE: usize = 2;

pub(crate) struct Sample {
    pub event: Event,
    pub untracked: Option<Untracked>,
    pub height: Option<f32>,
}

impl Sample {
    fn terminal(event: Event) -> Self {
        Self {
            event,
            untracked: None,
            height: None,
        }
    }
}

#[derive(Default)]
struct State {
    events: VecDeque<Sample>,
    untracked: Option<Untracked>,
    height: Option<f32>,
    closing: bool,
    finished: bool,
    failure: Option<String>,
    camera_permission: Option<bool>,
}

pub(crate) struct Queue {
    live: bool,
    state: Mutex<State>,
    changed: Condvar,
}

impl Queue {
    pub fn new(live: bool) -> Self {
        Self {
            live,
            state: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    pub fn next(&self) -> Option<Event> {
        let mut state = self.state.try_lock().ok()?;
        let sample = state.events.pop_front()?;
        state.untracked = sample.untracked;
        state.height = sample.height.or(state.height);
        self.changed.notify_all();
        Some(sample.event)
    }

    pub fn take_untracked(&self) -> Option<Untracked> {
        self.state.lock().unwrap().untracked.take()
    }

    pub fn body_height(&self) -> Option<f32> {
        self.state.lock().unwrap().height
    }

    /// A file producer waits with no native buffers held except its current
    /// sample. A live producer replaces the single pending result.
    pub fn send(&self, sample: Sample) -> bool {
        let mut state = self.state.lock().unwrap();
        if !self.live {
            state = self
                .changed
                .wait_while(state, |state| {
                    !state.closing && state.events.len() >= FILE_QUEUE_SIZE
                })
                .unwrap();
        }
        if state.closing {
            return false;
        }
        if self.live {
            state.events.clear();
        }
        state.events.push_back(sample);
        self.changed.notify_all();
        true
    }

    pub fn finish(&self, event: Event) {
        let mut state = self.state.lock().unwrap();
        if state.finished {
            return;
        }
        state.closing = true;
        state.finished = true;
        let event = state.failure.take().map_or(event, Event::Refused);
        state.events.push_back(Sample::terminal(event));
        self.changed.notify_all();
    }

    pub fn stop(&self) {
        let mut state = self.state.lock().unwrap();
        if state.closing {
            return;
        }
        state.closing = true;
        state.events.clear();
        state.untracked = None;
        self.changed.notify_all();
    }

    /// Ask the camera worker to release the device before returning its
    /// terminal error to the caller.
    pub fn camera_failed(&self, why: String) {
        let mut state = self.state.lock().unwrap();
        if state.closing {
            return;
        }
        state.closing = true;
        state.failure = Some(why);
        self.changed.notify_all();
    }

    pub fn closed(&self) -> bool {
        self.state.lock().unwrap().closing
    }

    pub fn until_closed(&self) {
        drop(
            self.changed
                .wait_while(self.state.lock().unwrap(), |state| !state.closing)
                .unwrap(),
        );
    }

    pub fn camera_permission(&self, granted: bool) {
        self.state.lock().unwrap().camera_permission = Some(granted);
        self.changed.notify_all();
    }

    pub fn wait_for_camera_permission(&self) -> Option<bool> {
        let state = self
            .changed
            .wait_while(self.state.lock().unwrap(), |state| {
                !state.closing && state.camera_permission.is_none()
            })
            .unwrap();
        if state.closing {
            return None;
        }
        state.camera_permission
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Picture;

    fn sample(time: f64) -> Sample {
        Sample {
            event: Event::NobodyThere,
            untracked: Some(Untracked {
                time,
                picture: Picture {
                    width: 0,
                    height: 0,
                    rgba: Vec::new(),
                },
            }),
            height: None,
        }
    }

    #[test]
    fn camera_keeps_latest_result_and_terminal_signal() {
        let queue = Queue::new(true);
        assert!(queue.send(sample(1.0)));
        assert!(queue.send(sample(2.0)));
        queue.camera_failed("Camera disconnected.".into());
        assert!(!queue.send(sample(3.0)));
        assert_eq!(queue.next(), Some(Event::NobodyThere));
        assert_eq!(queue.take_untracked().unwrap().time, 2.0);
        assert_eq!(queue.next(), None);
        queue.finish(Event::Ended);
        assert_eq!(
            queue.next(),
            Some(Event::Refused("Camera disconnected.".into()))
        );
        assert_eq!(queue.next(), None);
    }

    #[test]
    fn file_keeps_each_result_in_order() {
        let queue = Queue::new(false);
        assert!(queue.send(sample(1.0)));
        assert!(queue.send(sample(2.0)));
        queue.finish(Event::Ended);
        for time in [1.0, 2.0] {
            assert_eq!(queue.next(), Some(Event::NobodyThere));
            assert_eq!(queue.take_untracked().unwrap().time, time);
        }
        assert_eq!(queue.next(), Some(Event::Ended));
    }

    #[test]
    fn stopping_releases_a_file_producer() {
        let queue = Queue::new(false);
        assert!(queue.send(sample(1.0)));
        assert!(queue.send(sample(2.0)));
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| queue.send(sample(3.0)));
            queue.stop();
            assert!(!waiting.join().unwrap());
        });
        queue.finish(Event::Ended);
        assert_eq!(queue.next(), Some(Event::Ended));
    }
}
