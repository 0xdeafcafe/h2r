//! The draw loop: the process's main thread. It sleeps until something is
//! asked for, and draws only for a reader or a capture.
//!
//! ```text
//!  a change, a read level ─> dirty ─┐
//!  programs still compiling ────────┼─> someone reads? ─> draw ─> publish
//!  the settle time after a change ──┤        no: sleep
//!  mist that drifts ────────────────┘
//! ```
//!
//! A sketch is drawn as soon as it is read; the whole level is drawn out of
//! sight first ([`Level::warm`]).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_proto::{RpcError, code};
use agent_proto_render::CaptureReply;
use agent_proto_render::compare::{Rgba, write_png};

use crate::level::Level;
use crate::picture::{Frame, Pictures, Readers, read_rgba};
use crate::state::{Capture, Shared};

/// How long after a change, or after the last program waited to compile,
/// the level is drawn again: a program one frame asks for shows in a later
/// one.
pub const SETTLE: Duration = Duration::from_secs(2);
/// Between the frames of a settling picture.
const SETTLE_FRAME: Duration = Duration::from_millis(33);
/// How soon a sleeping reader is looked at again.
const ASLEEP: Duration = Duration::from_millis(50);
/// How long a capture waits for the picture to settle.
const CAPTURE_WAIT: Duration = Duration::from_secs(30);

/// When the picture on show is the one asked for.
#[derive(Debug, Default)]
pub struct Settling {
    until: Option<Instant>,
    next: Option<Instant>,
    dirty: bool,
}

impl Settling {
    /// Something of the picture changed.
    pub fn change(&mut self, now: Instant) {
        self.dirty = true;
        self.until = Some(now + SETTLE);
    }

    /// Whether a frame is due at `now`.
    pub fn due(&self, now: Instant) -> bool {
        self.dirty || (self.until.is_some() && self.next.is_none_or(|t| now >= t))
    }

    /// A frame was drawn with `queued` programs waiting to compile.
    pub fn drew(&mut self, now: Instant, queued: usize) {
        self.dirty = false;
        if queued > 0 {
            self.until = Some(now + SETTLE);
        }
        self.next = Some(now + SETTLE_FRAME);
        if self.until.is_some_and(|t| now >= t) {
            self.until = None;
        }
    }

    /// Whether the next frame of a settled picture that moves is due.
    pub fn moves_at(&self, now: Instant) -> bool {
        self.next.is_none_or(|t| now >= t)
    }

    pub fn is_settled(&self) -> bool {
        !self.dirty && self.until.is_none()
    }

    /// When the next frame is due, with nothing new asked for.
    pub fn wake(&self) -> Option<Instant> {
        self.until.and(self.next)
    }
}

fn sooner(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Draws until [`Shared::end`].
pub fn run(ctx: &gfx::GfxContext, shared: &Arc<Shared>, pictures: &Pictures) {
    background::raise_current();
    let mut level = Level::new(ctx.clone(), Arc::clone(shared));
    let mut settling = Settling::default();
    let mut frame: Option<Frame> = None;
    let mut captures: Vec<(Capture, Instant)> = Vec::new();
    let (mut rev, mut base, mut drawn) = (0, 0, 0);
    let mut said: Option<String> = None;
    let mut until: Option<Instant> = None;
    loop {
        let woken = shared.wait(rev, until);
        if woken.end {
            return;
        }
        let now = Instant::now();
        let wanted = woken.wanted;
        if wanted.rev != rev {
            rev = wanted.rev;
            settling.change(now);
        }
        if wanted.base != base {
            // The last level's picture is not the new one's.
            base = wanted.base;
            (frame, drawn) = (None, 0);
            pictures.wait_for(base);
            answer(&mut captures, || {
                Err(RpcError::new(
                    code::UNAVAILABLE,
                    "a newer level took its place",
                ))
            });
        }
        captures.extend(woken.captures.into_iter().map(|c| (c, now + CAPTURE_WAIT)));
        if level.follow(&wanted) {
            settling.change(now);
        }
        level.paint(&wanted);

        let readers = pictures.readers(now);
        let seen = readers == Readers::Awake || !captures.is_empty();
        if seen && level.warm(&wanted) {
            settling.change(now);
        }
        let mist = wanted.mist.as_ref().filter(|_| wanted.look.dynamic);
        let moves = wanted.air.as_ref().is_some_and(|a| a.moves()) || mist.is_some_and(|m| m.moves());
        let falls = wanted.look.fog && level.weather_moves(&wanted);
        let drifts = seen && (wanted.look.fog && moves || falls);
        if seen
            && (settling.due(now) || drifts && settling.moves_at(now))
            && let Some(new) = level.draw(&wanted)
        {
            // A sketch does not change with the programs the level out of
            // sight waits for.
            let queued = if level.is_warming() {
                0
            } else {
                gfx::compile::Compiler::global().queued() + level.compiling(&wanted)
            };
            settling.drew(Instant::now(), queued);
            frame = Some(new);
            drawn += 1;
        }
        // A level being read is about to change its picture.
        let ready = level.is_ready(&wanted);
        let reading = level.is_reading() || level.is_ground_reading();
        let settled = ready && !reading && settling.is_settled();
        shared.say(wanted.serial, |s| {
            s.settled = settled;
            s.shown = level.shown();
            s.size = [wanted.size.0, wanted.size.1];
            s.frames = drawn;
            s.present = frame.as_ref().map_or(0, |f| f.seq);
        });

        let lets_go = level.let_go(now, shared.take_spare());

        // A capture is of the settled picture, or of what there is once its
        // wait is over.
        let mut again = None;
        if !ready && !level.is_reading() {
            let why = shared
                .status()
                .why
                .unwrap_or_else(|| "no level is open".into());
            answer(&mut captures, || {
                Err(RpcError::new(code::UNAVAILABLE, why.clone()))
            });
        } else if let Some(shot) = frame
            .as_ref()
            .filter(|_| settled || captures.iter().any(|(_, t)| now >= *t))
        {
            if !captures.is_empty() {
                let reply = capture(ctx, shot);
                answer(&mut captures, || reply.clone());
            }
        } else if captures.iter().any(|(_, t)| now >= *t) {
            answer(&mut captures, || {
                Err(RpcError::new(code::TIMEOUT, "the level is still opening"))
            });
        }
        if let Some(shown) = &frame {
            match pictures.publish(ctx, shown) {
                Ok(next) => again = next,
                Err(why) => {
                    if said.as_ref() != Some(&why) {
                        eprintln!("level-view: {why}");
                        said = Some(why);
                    }
                    again = Some(now + ASLEEP);
                }
            }
        }
        // Give the live picture first use of every wake, even when a whole
        // picker's worth of offscreen views is queued.
        if let Some(request) = woken.bsp_request {
            request.answer(shared, |picture| level.bsp_picture(&wanted, picture));
        }
        until = sooner(again, captures.iter().map(|(_, t)| *t).min());
        if seen && ready {
            until = sooner(until, settling.wake());
            until = sooner(until, settling.next.filter(|_| drifts));
        }
        if seen && level.is_warming() {
            until = sooner(until, Some(now + SETTLE_FRAME));
        }
        if readers == Readers::Asleep {
            until = sooner(until, Some(now + ASLEEP));
        }
        until = sooner(until, lets_go);
    }
}

fn answer(
    captures: &mut Vec<(Capture, Instant)>,
    reply: impl Fn() -> Result<CaptureReply, RpcError>,
) {
    for (capture, _) in captures.drain(..) {
        let _ = capture.send(reply());
    }
}

/// Writes `frame` beside the game's own captures.
fn capture(ctx: &gfx::GfxContext, frame: &Frame) -> Result<CaptureReply, RpcError> {
    let failed = |why: String| RpcError::new(code::UNAVAILABLE, why);
    let pixels = read_rgba(ctx, frame).map_err(failed)?;
    let path: PathBuf = agent_proto::cache_dir().join("frames").join(format!(
        "level-view-{}-{}.png",
        std::process::id(),
        frame.seq
    ));
    write_png(
        &path,
        &Rgba {
            width: frame.size.0,
            height: frame.size.1,
            pixels,
        },
    )
    .map_err(|e| failed(e.to_string()))?;
    Ok(CaptureReply {
        path: path.display().to_string(),
        present: frame.seq,
        ..CaptureReply::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_settles_after_the_last_program_compiled() {
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let mut s = Settling::default();
        assert!(s.is_settled() && !s.due(t0) && s.wake().is_none());
        s.change(t0);
        assert!(s.due(t0) && !s.is_settled());
        s.drew(t0, 3);
        assert!(!s.due(at(10)), "the next frame is a settle frame away");
        assert!(s.due(at(40)));
        s.drew(at(1900), 1);
        s.drew(at(2100), 0);
        assert!(!s.is_settled(), "a program waited at 1.9 s");
        s.drew(at(4000), 0);
        assert!(s.is_settled() && !s.due(at(9000)) && s.wake().is_none());
        assert!(!s.moves_at(at(4010)) && s.moves_at(at(4040)), "drifting mist needs no settling");
    }

    #[test]
    fn a_change_is_drawn_at_once() {
        let t0 = Instant::now();
        let mut s = Settling::default();
        s.change(t0);
        s.drew(t0, 0);
        s.change(t0 + Duration::from_millis(1));
        assert!(s.due(t0 + Duration::from_millis(1)));
    }
}
