//! `shell.capture` in the window: the call asks, the window's next frame
//! answers. The API runs between frames and cannot draw, and a second Dear
//! ImGui context cannot run beside the window's own, so the request waits
//! here ([`WindowCapture::ask`]) until the window draws one frame of its own
//! UI into a texture it keeps for the read-back ([`WindowCapture::take`],
//! [`WindowCapture::finish`]). The picture is the window's UI at the
//! window's size, drawn whether or not the window is covered.

use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long a capture waits for a frame before the call is refused.
pub const WAIT: Duration = Duration::from_secs(15);

/// Frames the window draws after a capture is asked and before the one it
/// writes: a change queued for the window (a dialog or window opened, a menu
/// item run) is drawn by then, and a window that sizes itself to its content
/// has shown its first frame.
pub const SETTLE: u8 = 3;

/// One capture: asked, taken by the window's frame, finished.
#[derive(Default)]
pub struct WindowCapture {
    /// The file to write, until the window's frame takes the request.
    asked: Option<PathBuf>,
    /// Taken by a frame that has not finished it.
    drawing: bool,
    /// The outcome the call answers: the picture's pixel size, or why not.
    done: Option<Result<[u32; 2], String>>,
    /// The PNG being written off the UI thread ([`WindowCapture::finish_later`]).
    writing: Option<std::sync::mpsc::Receiver<Result<[u32; 2], String>>>,
    since: Option<Instant>,
    /// Frames still to pass before a frame takes the request.
    settle: u8,
}

impl WindowCapture {
    /// A capture is asked for, taken or finished and not yet answered.
    pub fn busy(&self) -> bool {
        self.asked.is_some() || self.drawing || self.done.is_some() || self.writing.is_some()
    }

    /// Asks for a picture at `out`. Refused while another is under way.
    pub fn ask(&mut self, out: PathBuf) -> Result<(), &'static str> {
        // A request nobody answered (its call was not parked) does not
        // hold the next one for ever.
        if self.since.is_some_and(|t| t.elapsed() > WAIT * 2) {
            *self = Self::default();
        }
        if self.busy() {
            return Err("another shell.capture is under way in the window");
        }
        self.asked = Some(out);
        self.settle = SETTLE;
        self.since = Some(Instant::now());
        Ok(())
    }

    /// How long the capture under way has been, if one is.
    pub fn running_for(&self) -> Option<Duration> {
        self.since.filter(|_| self.busy()).map(|t| t.elapsed())
    }

    /// A capture waits for the window's next frame.
    pub fn wanted(&self) -> bool {
        self.asked.is_some()
    }

    /// The window's frame takes the request: the file to write. The first
    /// [`SETTLE`] frames after the ask do not: they draw what the agent
    /// queued, and the next one is the picture.
    pub fn take(&mut self) -> Option<PathBuf> {
        if self.asked.is_some() && self.settle > 0 {
            self.settle -= 1;
            return None;
        }
        let out = self.asked.take()?;
        self.drawing = true;
        Some(out)
    }

    /// A frame has taken the request and has not finished it.
    pub fn drawing(&self) -> bool {
        self.drawing
    }

    /// The window's frame wrote the picture, or could not.
    pub fn finish(&mut self, r: Result<[u32; 2], String>) {
        self.drawing = false;
        self.done = Some(r);
    }

    /// The frame was read back; the PNG is written on a thread of its own
    /// (a big window's encode took over a second on the UI thread), and
    /// `rx` answers when it is.
    pub fn finish_later(&mut self, rx: std::sync::mpsc::Receiver<Result<[u32; 2], String>>) {
        self.drawing = false;
        self.writing = Some(rx);
    }

    /// The outcome once it is in; none while the frame is awaited. A
    /// request no frame took in [`WAIT`] answers as refused, and is
    /// dropped.
    pub fn poll(&mut self) -> Option<Result<[u32; 2], String>> {
        if let Some(rx) = &self.writing {
            match rx.try_recv() {
                Ok(r) => {
                    self.writing = None;
                    self.done = Some(r);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.writing = None;
                    self.done = Some(Err("the capture's writer stopped".into()));
                }
            }
        }
        if let Some(r) = self.done.take() {
            self.since = None;
            return Some(r);
        }
        if self.asked.is_some() && self.since.is_some_and(|t| t.elapsed() > WAIT) {
            self.asked = None;
            self.since = None;
            return Some(Err("the window drew no frame to capture within 15 s".into()));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_is_asked_taken_and_answered_once() {
        let mut c = WindowCapture::default();
        assert!(!c.wanted() && c.poll().is_none());
        c.ask("a.png".into()).unwrap();
        assert!(c.wanted());
        assert!(c.ask("b.png".into()).is_err());
        for _ in 0..SETTLE {
            assert_eq!(c.take(), None, "a settling frame writes nothing");
            assert!(c.wanted());
        }
        assert_eq!(c.take(), Some(PathBuf::from("a.png")));
        assert!(!c.wanted() && c.take().is_none());
        assert!(c.ask("b.png".into()).is_err(), "still drawing");
        c.finish(Ok([10, 20]));
        assert_eq!(c.poll(), Some(Ok([10, 20])));
        assert!(c.poll().is_none() && !c.busy());
        c.ask("c.png".into()).unwrap();
    }

    #[test]
    fn a_capture_written_off_the_ui_thread_answers_when_written() {
        let mut c = WindowCapture::default();
        c.ask("a.png".into()).unwrap();
        for _ in 0..SETTLE {
            assert_eq!(c.take(), None);
        }
        c.take().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        c.finish_later(rx);
        assert!(c.busy() && c.poll().is_none(), "still writing");
        tx.send(Ok([3, 4])).unwrap();
        assert_eq!(c.poll(), Some(Ok([3, 4])));
        assert!(!c.busy());
    }

    #[test]
    fn a_capture_no_frame_takes_times_out() {
        let mut c = WindowCapture::default();
        c.ask("a.png".into()).unwrap();
        c.since = Some(Instant::now() - WAIT - Duration::from_secs(1));
        assert!(matches!(c.poll(), Some(Err(_))));
        assert!(!c.busy());
    }
}
