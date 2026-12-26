//! `view.compare_renderers`: the level's picture from the renderer's own
//! process against the game's (docs/apps/studio/level-view.md, "The same
//! picture, checked"). Both pictures are the ones the World reads. While a
//! comparison waits, the process draws from the game's camera at the
//! game's size; then it follows the pane again.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use agent_proto::picture::PictureCamera;
use agent_proto_render::compare::{self, Rgba};
use serde_json::{Value, json};

use super::super::camera::{Mode, Pose};
use super::super::picture::{Frame, Picture};
use crate::app::App;
use crate::app::world::GameAt;

/// How long both pictures must hold still: longer than the process takes to
/// say where it is at rest ([`super::ASK_REST`]) and to settle again.
const HOLD: Duration = Duration::from_millis(1500);
/// How long they may take to.
const WAIT: Duration = Duration::from_secs(90);
/// How many comparisons' pictures are kept in a session.
const KEPT: u64 = 5;
/// How far a frame's eye and direction may be from the pose asked for.
const SAME: f32 = 1e-3;

type Answer = Result<Value, String>;

/// The comparison under way and the last one's answer.
#[derive(Debug, Default)]
pub struct Comparison {
    id: u64,
    run: Option<Run>,
    last: Option<Answer>,
    /// Where the pictures go, in place of Studio's output directory.
    pub(crate) pictures: Option<PathBuf>,
}

#[derive(Debug)]
struct Run {
    /// The level it is for (`Session::world_rev`).
    world: u64,
    since: Instant,
    /// What the game draws, once its picture is there.
    view: Option<(Pose, [u32; 2])>,
    /// Since when both pictures have been of `view`.
    held: Option<Instant>,
    waits_for: &'static str,
    /// The pictures are being compared.
    work: Option<mpsc::Receiver<Answer>>,
}

impl Comparison {
    /// The camera and size the process draws at for a comparison.
    pub(super) fn view(&self) -> Option<(Pose, [u32; 2])> {
        self.run.as_ref().filter(|run| run.work.is_none())?.view
    }

    pub fn json(&self) -> Value {
        let state = match (&self.run, &self.last) {
            (Some(run), _) if run.work.is_some() => "comparing",
            (Some(_), _) => "waiting",
            (None, Some(Ok(_))) => "done",
            (None, Some(Err(_))) => "failed",
            (None, None) => "idle",
        };
        json!({
            "id": self.id,
            "state": state,
            "waits_for": self.run.as_ref().filter(|run| run.work.is_none()).map(|run| run.waits_for),
            "why": self.last.as_ref().and_then(|last| last.as_ref().err()),
            "result": self.last.as_ref().and_then(|last| last.as_ref().ok()),
        })
    }

    fn picture_path(&self, id: u64, which: &str) -> PathBuf {
        self.pictures
            .clone()
            .unwrap_or_else(|| studio_proto::output_dir().join("view/compare"))
            .join(format!("{}-{id}-{which}.png", std::process::id()))
    }
}

/// Why the two pictures cannot be compared as things are.
fn refusal(app: &App) -> Option<String> {
    let view = &app.pairing.level_view;
    if app.session.source().is_none() {
        return Some("no level is open".into());
    }
    if let Some(why) = view.failure() {
        return Some(format!("the renderer has no picture of the level: {why}"));
    }
    if !view.is_running() {
        return Some("the renderer's process does not run (game.status, level_view)".into());
    }
    let paused = match crate::api::preview::paired(app) {
        Ok((_, paused)) => paused,
        Err(e) => return Some(e.message),
    };
    if app.game_at() != GameAt::Here {
        return Some("the game is not on the open level".into());
    }
    if !paused && !app.pairing.held {
        return Some("the game is playing, so its picture moves: stop Play or game.pause first".into());
    }
    // The editor's camera may only not have been sent yet, which a
    // comparison waits for ([`Run::missing`]).
    if app.pairing.view.drawn().is_none() && app.pairing.view.mode() == Mode::Player {
        return Some("the game draws from its player's view: game.camera {\"mode\":\"editor\"} first".into());
    }
    None
}

/// Starts a comparison. An error is why it cannot be made.
pub(crate) fn start(app: &mut App, now: Instant) -> Result<(), String> {
    if app.pairing.level_view.compare.run.is_some() {
        return Err("a comparison is under way (view.compare_renderers.status)".into());
    }
    if let Some(why) = refusal(app) {
        return Err(why);
    }
    let world = app.session.world_rev();
    let comparison = &mut app.pairing.level_view.compare;
    comparison.id += 1;
    comparison.last = None;
    comparison.run = Some(Run { world, since: now, view: None, held: None, waits_for: "the game's picture", work: None });
    if let Some(old) = comparison.id.checked_sub(KEPT) {
        for which in ["game", "renderer", "diff"] {
            let _ = std::fs::remove_file(comparison.picture_path(old, which));
        }
    }
    Ok(())
}

/// Once a frame, after the process was told of the level.
pub(super) fn drive(app: &mut App, now: Instant) {
    let Some(mut run) = app.pairing.level_view.compare.run.take() else { return };
    let end = run.step(app, now);
    let comparison = &mut app.pairing.level_view.compare;
    match end {
        Some(answer) => comparison.last = Some(answer),
        None => comparison.run = Some(run),
    }
}

impl Run {
    fn step(&mut self, app: &mut App, now: Instant) -> Option<Answer> {
        if let Some(work) = &self.work {
            return match work.try_recv() {
                Ok(answer) => Some(answer),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("the comparison stopped".into())),
            };
        }
        if app.session.world_rev() != self.world {
            return Some(Err("another level was opened".into()));
        }
        if let Some(why) = refusal(app) {
            return Some(Err(why));
        }
        if let Some(what) = self.missing(app, now) {
            (self.waits_for, self.held) = (what, None);
            let late = now.saturating_duration_since(self.since) >= WAIT;
            return late.then(|| Err(format!("still waiting for {what} after {} s", WAIT.as_secs())));
        }
        self.waits_for = "both pictures to hold still";
        if now.saturating_duration_since(*self.held.get_or_insert(now)) < HOLD {
            return None;
        }
        match self.compare(app, now) {
            Ok(work) => self.work = Some(work),
            Err(why) => return Some(Err(why)),
        }
        None
    }

    /// What is not there yet. Learns the game's camera and size.
    fn missing(&mut self, app: &mut App, now: Instant) -> Option<&'static str> {
        let Some(pose) = app.pairing.view.drawn() else {
            return Some("the game's camera");
        };
        let game = app.pairing.picture.as_mut().and_then(|picture| {
            picture.poll(now);
            picture.frame().map(|f| [f.width, f.height])
        });
        let Some(size) = game else {
            return Some("the game's picture");
        };
        if self.view != Some((pose, size)) {
            self.view = Some((pose, size));
            return Some("the renderer to take the game's camera");
        }
        let view = &app.pairing.level_view;
        if !view.shows(self.world) || view.edits.waiting() || view.catching_up(self.world) {
            return Some("the renderer's whole picture of the level");
        }
        let frame = view.picture().and_then(Picture::frame);
        let same = frame.is_some_and(|f| [f.width, f.height] == size && f.camera.is_some_and(|c| looks_from(&c, &pose)));
        (!same).then_some("the renderer to draw from the game's camera")
    }

    /// Takes both pictures and compares them on a thread of its own.
    fn compare(&self, app: &mut App, now: Instant) -> Result<mpsc::Receiver<Answer>, String> {
        let game = app.pairing.picture.as_mut().and_then(|p| p.snapshot(now)).cloned();
        let game = game.ok_or("the game's picture went away")?;
        let view = &mut app.pairing.level_view;
        let renderer = view.picture_mut().and_then(|p| p.snapshot(now)).cloned();
        let renderer = renderer.ok_or("the renderer's picture went away")?;
        let [at_game, at_renderer, at_diff] =
            ["game", "renderer", "diff"].map(|which| view.compare.picture_path(view.compare.id, which));
        let facts = json!({
            "game": {"path": at_game, "camera": game.camera, "tick": game.tick},
            "renderer": {
                "path": at_renderer,
                "camera": renderer.camera,
                "gaps": view.said.status.gaps,
                "edits": view.edits_json(self.world),
            },
        });
        // What the game draws over the level and the process does not.
        let over = [("markers", app.pairing.placements.drawn_by_game()), ("gizmo", app.pairing.gizmo.drawn_by_game())];
        let over: Vec<&str> = over.into_iter().filter_map(|(name, drawn)| drawn.then_some(name)).collect();
        let (send, answer) = mpsc::channel();
        std::thread::Builder::new()
            .name("h2studio-compare".into())
            .spawn(move || {
                let made = pixels(game).and_then(|game| {
                    let renderer = pixels(renderer)?;
                    let mut made = differ(&game, &renderer, [at_game, at_renderer, at_diff])?;
                    for key in ["game", "renderer"] {
                        made[key] = facts[key].clone();
                    }
                    made["over_the_game"] = json!(over);
                    Ok(made)
                });
                let _ = send.send(made);
            })
            .map_err(|e| format!("no thread to compare on: {e}"))?;
        Ok(answer)
    }
}

/// Whether a frame's camera stands where `pose` does and looks the same way.
fn looks_from(camera: &PictureCamera, pose: &Pose) -> bool {
    let (sy, cy) = pose.yaw.sin_cos();
    let (sp, cp) = pose.pitch.sin_cos();
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= SAME);
    near(camera.position, pose.eye) && near(camera.forward, [cy * cp, sy * cp, sp])
}

fn pixels(frame: Frame) -> Result<Rgba, String> {
    if frame.rgba.is_empty() {
        return Err("a picture's pixels did not read".into());
    }
    Ok(Rgba { width: frame.width, height: frame.height, pixels: frame.rgba })
}

/// The numbers of `render.compare`, the share of pixels that differ, and
/// the game's picture, the renderer's and their difference written to `to`.
fn differ(game: &Rgba, renderer: &Rgba, to: [PathBuf; 3]) -> Answer {
    let (mut reply, diff) = compare::compare(game, renderer, true).map_err(|e| e.to_string())?;
    let diff = diff.ok_or("no difference picture was made")?;
    for (path, picture) in to.iter().zip([game, renderer, &diff]) {
        compare::write_png(path, picture).map_err(|e| e.to_string())?;
    }
    reply.diff = Some(to[2].display().to_string());
    let of = u64::from(game.width) * u64::from(game.height);
    let mut made = serde_json::to_value(&reply).map_err(|e| e.to_string())?;
    made["share"] = json!(reply.differing as f64 / of.max(1) as f64);
    Ok(made)
}

#[cfg(all(test, unix))]
#[path = "compare_tests.rs"]
mod tests;
