//! What the clients asked for and what the draw loop says back: the only
//! state the socket's threads and the draw loop share. A newer value takes
//! the place of an older one that was not drawn yet.

use std::sync::{Condvar, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use agent_proto::{RpcError, code};
use agent_proto_render::{CaptureReply, ViewParams, ViewRequest};
use scenario_edit::geometry::Marker;

use crate::wire::{LookParams, OpenParams, PlaceParams, State, Status};

/// The picture's size before a client gives one.
pub const DEFAULT_SIZE: (u32, u32) = (1280, 720);

/// The lens of a pose that names none, horizontal degrees across 4:3.
pub const DEFAULT_FOV: f32 = 70.0;

/// A camera as `render.view` gives it: radians, and the lens in horizontal
/// degrees across 4:3.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub eye: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
}

/// The newest value of each thing asked for.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub serial: u64,
    pub open: Option<OpenParams>,
    pub look: LookParams,
    /// The placements of open `serial`, once a client gave them.
    pub placements: Option<std::sync::Arc<Vec<Marker>>>,
    /// None draws from the level's opening camera.
    pub pose: Option<Pose>,
    pub size: (u32, u32),
    /// Moves on with each change to any of the above.
    pub rev: u64,
}

/// A `render.capture` waiting for its picture.
pub type Capture = mpsc::Sender<Result<CaptureReply, RpcError>>;

struct Inner {
    wanted: Wanted,
    captures: Vec<Capture>,
    status: Status,
    /// When the open level was asked for.
    opened: Instant,
    /// Set by anything the loop must look at that is not in `wanted`.
    poked: bool,
    end: bool,
}

/// The state shared by the threads.
pub struct Shared {
    inner: Mutex<Inner>,
    changed: Condvar,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                wanted: Wanted {
                    serial: 0,
                    open: None,
                    look: LookParams::default(),
                    placements: None,
                    pose: None,
                    size: DEFAULT_SIZE,
                    rev: 0,
                },
                captures: Vec::new(),
                status: Status {
                    size: [DEFAULT_SIZE.0, DEFAULT_SIZE.1],
                    ..Status::default()
                },
                opened: Instant::now(),
                poked: false,
                end: false,
            }),
            changed: Condvar::new(),
        }
    }
}

/// What woke the draw loop.
pub struct Woken {
    pub wanted: Wanted,
    pub captures: Vec<Capture>,
    pub end: bool,
}

fn invalid(why: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, why)
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn change<T>(&self, with: impl FnOnce(&mut Inner) -> T) -> T {
        let out = {
            let mut inner = self.lock();
            let out = with(&mut inner);
            inner.wanted.rev += 1;
            out
        };
        self.changed.notify_all();
        out
    }

    /// `level.open`: this level in place of any other. Its placements and
    /// its camera are its own until a client gives them.
    pub fn open(&self, params: OpenParams) -> Result<u64, RpcError> {
        if params.name.is_empty() {
            return Err(invalid("name is empty"));
        }
        Ok(self.change(|inner| {
            let w = &mut inner.wanted;
            w.serial += 1;
            w.placements = None;
            w.pose = None;
            inner.opened = Instant::now();
            inner.status = Status {
                serial: w.serial,
                name: Some(params.name.clone()),
                state: State::Opening,
                size: [w.size.0, w.size.1],
                ..Status::default()
            };
            w.open = Some(params);
            w.serial
        }))
    }

    pub fn look(&self, look: LookParams) -> Result<(), RpcError> {
        if scenario_edit::native_view::Lighting::from_id(&look.view).is_none() {
            return Err(invalid(format!(
                "no Lighting look is named {:?}",
                look.view
            )));
        }
        let sun = match look.sun {
            crate::wire::SunAt::Own => [0.0, 0.0],
            crate::wire::SunAt::Hour(h) => [h, 0.0],
            crate::wire::SunAt::Angles(a) => a,
        };
        if !sun
            .iter()
            .chain([&look.sun_scale])
            .chain(look.tag_sun.iter().flatten())
            .all(|v| v.is_finite())
        {
            return Err(invalid("the sun is not finite"));
        }
        if let Some(clouds) = &look.clouds {
            clouds
                .check()
                .map_err(|e| invalid(format!("clouds: {e}")))?;
        }
        self.change(|inner| inner.wanted.look = look);
        Ok(())
    }

    /// `level.place`: refused for a level that is not the open one, whose
    /// blocks are another map's.
    pub fn place(&self, params: PlaceParams) -> Result<usize, RpcError> {
        let markers = params
            .placements
            .iter()
            .map(|p| p.marker())
            .collect::<Result<Vec<_>, _>>()
            .map_err(invalid)?;
        let count = markers.len();
        let mut inner = self.lock();
        if params.serial != inner.wanted.serial {
            return Err(invalid(format!(
                "the placements are of open {}, and open {} is the level",
                params.serial, inner.wanted.serial
            )));
        }
        inner.wanted.placements = Some(std::sync::Arc::new(markers));
        inner.wanted.rev += 1;
        drop(inner);
        self.changed.notify_all();
        Ok(count)
    }

    /// `render.view`: a pose, or the level's opening camera again. A pose
    /// with no lens keeps the last one's.
    pub fn view(&self, params: &ViewParams) -> Result<(), RpcError> {
        let request = params.check().map_err(invalid)?;
        self.change(|inner| {
            inner.wanted.pose = match request {
                ViewRequest::Reset => None,
                ViewRequest::Pose {
                    eye,
                    yaw,
                    pitch,
                    fov,
                } => {
                    let fov = fov
                        .or(inner.wanted.pose.map(|p| p.fov))
                        .unwrap_or(DEFAULT_FOV);
                    Some(Pose {
                        eye,
                        yaw,
                        pitch,
                        fov,
                    })
                }
            };
        });
        Ok(())
    }

    pub fn resize(&self, size: (u32, u32)) {
        self.change(|inner| {
            inner.wanted.size = size;
            inner.status.size = [size.0, size.1];
        });
    }

    /// `render.capture`: answered by the draw loop once the picture has
    /// settled.
    pub fn capture(&self) -> Result<mpsc::Receiver<Result<CaptureReply, RpcError>>, RpcError> {
        let (tx, rx) = mpsc::channel();
        {
            let mut inner = self.lock();
            match inner.status.state {
                State::Empty => return Err(RpcError::new(code::UNAVAILABLE, "no level is open")),
                State::Failed => {
                    let why = inner.status.why.clone().unwrap_or_default();
                    return Err(RpcError::new(
                        code::UNAVAILABLE,
                        format!("the level did not open: {why}"),
                    ));
                }
                State::Opening | State::Ready => inner.captures.push(tx),
            }
        }
        self.changed.notify_all();
        Ok(rx)
    }

    pub fn status(&self) -> Status {
        self.lock().status.clone()
    }

    /// How long ago the open level was asked for.
    pub fn opening_for(&self) -> Duration {
        self.lock().opened.elapsed()
    }

    /// The draw loop's word on open `serial`, dropped when a newer open
    /// took its place.
    pub fn say(&self, serial: u64, with: impl FnOnce(&mut Status)) {
        let mut inner = self.lock();
        if inner.status.serial == serial {
            with(&mut inner.status);
        }
    }

    /// Whether open `serial` is still the one wanted.
    pub fn is_current(&self, serial: u64) -> bool {
        self.lock().wanted.serial == serial
    }

    /// Wakes the draw loop: a picture opened or a level finished reading.
    pub fn poke(&self) {
        self.lock().poked = true;
        self.changed.notify_all();
    }

    /// Ends the draw loop.
    pub fn end(&self) {
        self.lock().end = true;
        self.changed.notify_all();
    }

    /// The draw loop's wait: until something past `rev` is wanted, a
    /// capture or a poke comes, or `until`.
    pub fn wait(&self, rev: u64, until: Option<Instant>) -> Woken {
        let mut inner = self.lock();
        loop {
            let left = until.map(|t| t.saturating_duration_since(Instant::now()));
            if inner.end
                || inner.poked
                || inner.wanted.rev != rev
                || !inner.captures.is_empty()
                || left == Some(Duration::ZERO)
            {
                inner.poked = false;
                return Woken {
                    wanted: inner.wanted.clone(),
                    captures: std::mem::take(&mut inner.captures),
                    end: inner.end,
                };
            }
            inner = match left {
                Some(left) => {
                    self.changed
                        .wait_timeout(inner, left)
                        .unwrap_or_else(|e| e.into_inner())
                        .0
                }
                None => self.changed.wait(inner).unwrap_or_else(|e| e.into_inner()),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(name: &str) -> OpenParams {
        OpenParams {
            name: name.into(),
            map: "x.map".into(),
            region: None,
            store: None,
            shared: None,
            discs: Vec::new(),
            bakes: None,
        }
    }

    #[test]
    fn a_newer_open_replaces_the_one_before_with_its_camera_and_placements() {
        let s = Shared::default();
        assert_eq!(s.open(open("first")), Ok(1));
        s.view(&ViewParams {
            eye: Some([1.0; 3]),
            yaw: Some(0.0),
            pitch: Some(0.0),
            fov: Some(60.0),
            reset: false,
        })
        .unwrap();
        s.place(PlaceParams {
            serial: 1,
            placements: Vec::new(),
        })
        .unwrap();
        assert_eq!(s.open(open("second")), Ok(2));
        let w = s.wait(0, None).wanted;
        assert_eq!((w.serial, w.pose, w.placements.is_none()), (2, None, true));
        assert_eq!(w.open.unwrap().name, "second");
        assert!(
            s.place(PlaceParams {
                serial: 1,
                placements: Vec::new()
            })
            .is_err(),
            "the first level's placements are refused"
        );
        // The first read's word comes late and is dropped.
        s.say(1, |st| st.state = State::Failed);
        assert_eq!(s.status().state, State::Opening);
        assert!(s.is_current(2) && !s.is_current(1));
    }

    #[test]
    fn a_pose_with_no_lens_keeps_the_last_one() {
        let s = Shared::default();
        let pose = |fov| ViewParams {
            eye: Some([0.0; 3]),
            yaw: Some(1.0),
            pitch: Some(0.5),
            fov,
            reset: false,
        };
        s.view(&pose(None)).unwrap();
        assert_eq!(s.wait(0, None).wanted.pose.unwrap().fov, DEFAULT_FOV);
        s.view(&pose(Some(40.0))).unwrap();
        s.view(&pose(None)).unwrap();
        assert_eq!(s.wait(0, None).wanted.pose.unwrap().fov, 40.0);
        s.view(&ViewParams {
            reset: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(s.wait(0, None).wanted.pose, None);
        assert!(s.view(&ViewParams::default()).is_err());
    }

    #[test]
    fn the_wait_ends_at_its_deadline_and_on_each_kind_of_change() {
        let s = Shared::default();
        let woken = s.wait(0, Some(Instant::now()));
        assert_eq!(woken.wanted.rev, 0);
        s.resize((640, 480));
        assert_eq!(s.wait(0, None).wanted.size, (640, 480));
        s.poke();
        assert!(!s.wait(1, None).end);
        s.end();
        assert!(s.wait(1, None).end);
    }

    #[test]
    fn a_capture_with_no_level_is_refused() {
        let s = Shared::default();
        assert_eq!(s.capture().unwrap_err().code, code::UNAVAILABLE);
        s.open(open("a")).unwrap();
        let answer = s.capture().unwrap();
        assert_eq!(s.wait(1, None).captures.len(), 1);
        assert!(answer.recv().is_err(), "the loop dropped it");
    }

    #[test]
    fn a_look_no_renderer_has_is_refused() {
        let s = Shared::default();
        assert!(
            s.look(LookParams {
                view: "sepia".into(),
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            s.look(LookParams {
                sun_scale: f32::NAN,
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            s.look(LookParams {
                view: "flat".into(),
                ..Default::default()
            })
            .is_ok()
        );
    }
}
