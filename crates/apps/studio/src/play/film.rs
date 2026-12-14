//! The film player's session (docs/apps/studio/films.md, "The film
//! player"): Studio's one game session replays a film.
//!
//! Opening a film launches `h2 theater play <film> --editor` as the
//! session's process ([`launch::Launch::film`]): the film's game on the
//! film's map, from its game start, in a window Studio holds. Its picture
//! comes through `render.picture` like any own game's, and the transport is
//! the player's `theater.*` methods: the film's state is read every
//! [`POLL`] into `app.films.player`, and the browser's and the API's
//! [`FilmOp`]s become `theater.play`, `.pause`, `.seek`, `.speed`, `.step`,
//! `.camera` and `.screenshot`. A screenshot gets the map, the tick, the
//! camera and the film written into it (`films::png_meta`). A clip (Theater's saved
//! range, `films::ClipPlay`) seeks to its in on the first state and is
//! paused at its out (`Player::clip_step`).

use std::path::Path;
use std::time::{Duration, Instant};

use agent_proto::RpcError;
use agent_proto::theater::{ScreenshotSaved, State};
use serde_json::Value;

use super::link::Purpose;
use super::{Play, launch, stage};
use crate::app::App;
use crate::app::films::{FilmOp, Phase, Pose, ShotMeta, png_meta};

/// How often the film's state is read.
pub const POLL: Duration = Duration::from_millis(200);

impl Play {
    /// The film the session plays, if it is a film's.
    pub fn film(&self) -> Option<&Path> {
        self.film.as_deref()
    }

    /// The session is the film's and paired.
    fn film_live(&self) -> bool {
        self.film.is_some() && self.is_paired() && self.endpoint() == self.child_endpoint.as_ref()
    }

    pub(super) fn film_request(&mut self, app: &mut App, op: FilmOp) {
        match op {
            FilmOp::Open(path, expected) => {
                // Another launch can win between the dialog and this frame.
                // A confirmation never follows it to the new game.
                if expected != app.pairing.resolver.stamp() || (expected.is_none() && self.child.is_some()) {
                    let why = "The game session changed. Open the film again.";
                    app.films.player.phase = Phase::Ended(Some(why.into()));
                    app.error(why);
                    return;
                }
                if let Err(why) = self.start_film(app, &path) {
                    app.films.player.phase = Phase::Ended(Some(why.clone()));
                    app.error(format!("Film: {why}"));
                }
            }
            FilmOp::Close => {
                if self.film.is_some() {
                    self.stop_game(app);
                    Self::back_to_map(app);
                }
                app.films.player.phase = Phase::Idle;
            }
            op => {
                if !self.film_live() {
                    app.films.player.note = Some(match app.films.player.phase {
                        Phase::Starting => "The film is still starting".into(),
                        _ => "No film is playing: open one first".into(),
                    });
                    return;
                }
                let Some(method) = op.method() else { return };
                if let FilmOp::Step(_) = op
                    && !app.films.player.state.as_ref().is_some_and(|s| s.paused)
                {
                    self.call(agent_proto::theater::PAUSE, Value::Null, Purpose::Film("pause"));
                }
                if let FilmOp::Camera(c) = &op {
                    app.films.player.camera = Some(c.clone());
                }
                app.films.player.note = None;
                self.call(method, op.params(), Purpose::Film(short(method)));
                // The state shows what the op did on the next read.
                self.film_poll = Some(Instant::now());
            }
        }
    }

    /// Launch the film player on `path`: it replaces the game Studio
    /// started; a game Studio only connected to is never replaced.
    fn start_film(&mut self, app: &mut App, path: &Path) -> Result<(), String> {
        if !path.is_file() {
            return Err(format!("{} is not a film file", path.display()));
        }
        let before = stage::Preflight::here(app, &self.h2_path);
        before.check().map_err(|r| r.why())?;
        let map = app.films.player.film.as_ref().map(|f| f.map.clone()).filter(|m| !m.is_empty());
        let mut launch: launch::Launch = self.unbound_launch(before, map.unwrap_or_else(|| "film".into()))?;
        launch.film = Some(path.to_owned());
        launch.size = app.films.player.view_size.or(self.world_size);
        self.run_launch(app, launch)?;
        self.film = Some(path.to_owned());
        app.films.film_session = app.pairing.resolver.stamp();
        self.film_poll = Some(Instant::now() + POLL);
        app.films.player.phase = Phase::Starting;
        app.films.player.note = None;
        Ok(())
    }

    /// Once a frame: read the film's state when it is due.
    pub(super) fn film_tick(&mut self, app: &mut App, now: Instant) {
        if !self.film_live() {
            return;
        }
        if self.film_poll.is_some_and(|at| now < at) {
            return;
        }
        self.film_poll = Some(now + POLL);
        self.call(agent_proto::theater::STATE, Value::Null, Purpose::Film("state"));
        let _ = app;
    }

    /// The film's game ended (stopped, or exited on its own).
    pub(super) fn film_gone(&mut self, app: &mut App) {
        if self.film.take().is_none() {
            return;
        }
        self.film_poll = None;
        app.films.film_session = None;
        let player = &mut app.films.player;
        if player.phase != Phase::Idle {
            let why = app.pairing.start_failure.clone();
            player.phase = Phase::Ended(why);
        }
    }

    pub(super) fn film_answer(&mut self, app: &mut App, what: &'static str, result: Result<Value, RpcError>) {
        let now = Instant::now();
        match (what, result) {
            ("state", Ok(v)) => match serde_json::from_value::<State>(v) {
                Ok(state) => {
                    app.films.player.take_state(state, now);
                    // A clip seeks to its in once the film answers, and
                    // pauses at its out.
                    if let Some(op) = app.films.player.clip_step() {
                        self.film_request(app, op);
                    }
                }
                Err(e) => app.films.player.note = Some(format!("The film's state was unreadable: {e}")),
            },
            // The player answers state only once the film's first update has
            // run: until then the film is starting.
            ("state", Err(_)) => {}
            ("screenshot", Ok(v)) => match serde_json::from_value::<ScreenshotSaved>(v) {
                Ok(saved) => self.film_shot_saved(app, saved),
                Err(e) => app.films.player.note = Some(format!("The screenshot's answer was unreadable: {e}")),
            },
            (what, Err(e)) => app.films.player.note = Some(format!("{what}: {}", e.message)),
            (_, Ok(_)) => {}
        }
    }

    /// Write what Studio knows into the saved picture, and list it.
    fn film_shot_saved(&mut self, app: &mut App, saved: ScreenshotSaved) {
        let player = &app.films.player;
        let pose = player.state.as_ref().and_then(|s| s.camera_pose).map(|p| Pose {
            position: p.position,
            yaw: p.yaw,
            pitch: p.pitch,
            fov: p.fov,
        });
        let meta = ShotMeta {
            map: player.film.as_ref().map(|f| f.map.clone()).filter(|m| !m.is_empty()),
            camera: pose,
            tick: Some(saved.tick),
            film: player.film.as_ref().map(|f| f.path.display().to_string()),
        };
        if let Err(why) = png_meta::write(&saved.path, &meta.texts()) {
            app.films.player.note = Some(format!("The screenshot was saved without its map and camera: {why}"));
        }
        app.films.player.last_shot = Some(saved.path.clone());
        app.films.notice = Some(format!("Saved {}", saved.path.display()));
        app.films.pictures.forget(&saved.path);
        let root = app.data_root();
        app.films.rescan(&root);
    }
}

/// `theater.seek` is `seek`.
fn short(method: &'static str) -> &'static str {
    method.strip_prefix("theater.").unwrap_or(method)
}
