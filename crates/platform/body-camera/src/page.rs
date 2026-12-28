//! A web page in place of the Mac: the browser has the camera, the video and
//! what finds a person in them, so this asks for them and is told
//! (docs/apps/studio-web/web-editor.md, "A person in front of the camera").
//! The program takes [`asks`] each frame and does them, and what comes of
//! them is told to [`cameras_are`], [`picked`], [`seen`], [`ended`] and
//! [`failed`].

use std::cell::RefCell;
use std::path::PathBuf;

use crate::{CameraInfo, Event, From, Picture, Result, Untracked};

/// What the browser is to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Name the cameras. It opens none and asks the person nothing.
    Cameras,
    /// Let the person pick a video.
    Pick,
    /// Open a camera, or the video that was picked, for the session `turn`.
    Start { turn: u32, from: From },
    /// The last picture was taken: the next may come.
    Took,
    /// Let go of the camera or the video.
    Stop,
}

/// What came that no session has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Cameras(Vec<CameraInfo>),
    /// The name of the video that was picked.
    Picked(String),
}

struct Sample {
    event: Event,
    untracked: Option<Untracked>,
}

#[derive(Default)]
struct State {
    /// The session that runs. A picture of one before it is dropped.
    turn: u32,
    asks: Vec<Ask>,
    news: Vec<News>,
    /// The cameras were asked for and are not known yet.
    looking: bool,
    /// One picture at the most: the browser waits until it was taken.
    waits: Vec<Sample>,
    untracked: Option<Untracked>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

fn with<T>(run: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(run)
}

/// What the browser is to do now, in order. Taken once.
pub fn asks() -> Vec<Ask> {
    with(|s| std::mem::take(&mut s.asks))
}

/// What came since the last time. Taken once.
pub fn news() -> Vec<News> {
    with(|s| std::mem::take(&mut s.news))
}

/// Ask which cameras there are. They come as [`News::Cameras`].
pub fn look() {
    with(|s| {
        if !std::mem::replace(&mut s.looking, true) {
            s.asks.push(Ask::Cameras);
        }
    });
}

/// Let the person pick a video. Its name comes as [`News::Picked`].
pub fn pick() {
    with(|s| s.asks.push(Ask::Pick));
}

pub fn cameras_are(cameras: Vec<CameraInfo>) {
    with(|s| {
        s.looking = false;
        s.news.push(News::Cameras(cameras));
    });
}

pub fn picked(name: String) {
    with(|s| s.news.push(News::Picked(name)));
}

/// A picture of the session `turn`, and the person in it as
/// [`mocap::landmarks`] has them.
pub fn seen(turn: u32, time: f64, picture: Picture, person: Option<&[f32]>) {
    let size = [picture.width, picture.height];
    let sample = match person.and_then(|numbers| mocap::landmarks::frame(time, numbers, size)) {
        Some(frame) => Sample { event: Event::Frame { frame, picture }, untracked: None },
        None => Sample { event: Event::NobodyThere, untracked: Some(Untracked { time, picture }) },
    };
    say(turn, sample);
}

/// The video is over, or the camera was taken away.
pub fn ended(turn: u32) {
    say(turn, Sample { event: Event::Ended, untracked: None });
}

pub fn failed(turn: u32, why: String) {
    say(turn, Sample { event: Event::Refused(why), untracked: None });
}

fn say(turn: u32, sample: Sample) {
    with(|s| {
        if s.turn == turn {
            s.waits.push(sample);
        }
    });
}

/// A session of the page.
pub struct Held(u32);

pub fn cameras() -> Vec<CameraInfo> {
    look();
    Vec::new()
}

pub fn start(from: From) -> Result<Held> {
    Ok(with(|s| {
        s.turn += 1;
        s.waits.clear();
        s.untracked = None;
        s.asks.push(Ask::Start { turn: s.turn, from });
        Held(s.turn)
    }))
}

impl Held {
    pub fn next(&self) -> Option<Event> {
        with(|s| {
            if s.turn != self.0 || s.waits.is_empty() {
                return None;
            }
            let sample = s.waits.remove(0);
            if matches!(sample.event, Event::Frame { .. } | Event::NobodyThere) {
                s.asks.push(Ask::Took);
            }
            s.untracked = sample.untracked;
            Some(sample.event)
        })
    }

    pub fn take_untracked(&self) -> Option<Untracked> {
        with(|s| s.untracked.take().filter(|_| s.turn == self.0))
    }

    /// The model does not measure: its metres are those of somebody of the
    /// usual height.
    pub fn body_height(&self) -> Option<f32> {
        None
    }

    pub fn stop(&self) {
        with(|s| {
            // A session is stopped once, and one before it is no more.
            if s.turn == self.0 {
                s.turn += 1;
                s.waits.clear();
                s.untracked = None;
                s.asks.push(Ask::Stop);
            }
        });
    }
}

/// A name of a video, as a session is asked for it.
pub fn video(name: &str) -> From {
    From::File(PathBuf::from(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Picture {
        Picture { width: 1, height: 1, rgba: vec![0; 4] }
    }

    #[test]
    fn a_picture_is_asked_for_after_the_one_before_was_taken() {
        let held = start(From::Camera("a".into())).unwrap();
        let turn = held.0;
        assert_eq!(asks(), [Ask::Start { turn, from: From::Camera("a".into()) }]);
        assert_eq!((held.next(), asks()), (None, Vec::new()));
        seen(turn, 0.5, picture(), None);
        assert_eq!(held.next(), Some(Event::NobodyThere));
        assert_eq!(held.take_untracked().map(|u| u.time), Some(0.5));
        assert_eq!(asks(), [Ask::Took]);
        ended(turn);
        assert_eq!((held.next(), asks()), (Some(Event::Ended), Vec::new()));
    }

    #[test]
    fn what_was_stopped_says_nothing_more() {
        let first = start(From::Camera(String::new())).unwrap();
        first.stop();
        first.stop();
        assert_eq!(asks().iter().filter(|a| **a == Ask::Stop).count(), 1);
        seen(first.0, 0.0, picture(), None);
        let second = start(video("a.mp4")).unwrap();
        failed(first.0, "late".into());
        assert_eq!((first.next(), second.next()), (None, None));
        first.stop();
        assert!(!asks().contains(&Ask::Stop), "the second one runs on");
        failed(second.0, "No".into());
        assert_eq!(second.next(), Some(Event::Refused("No".into())));
    }

    #[test]
    fn the_cameras_are_asked_for_once_until_they_are_known() {
        look();
        look();
        assert_eq!(asks(), [Ask::Cameras]);
        cameras_are(Vec::new());
        picked("a.mp4".into());
        assert_eq!(news(), [News::Cameras(Vec::new()), News::Picked("a.mp4".into())]);
        look();
        assert_eq!(asks(), [Ask::Cameras]);
    }
}
