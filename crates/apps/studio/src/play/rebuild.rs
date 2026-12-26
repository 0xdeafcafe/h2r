//! The engine edit loop's restart (docs/apps/studio/engine-loop.md): once
//! cargo has built the new `h2` ([`crate::app::rebuild`]), the World's
//! picture and the game's moment ([`moment`]) are kept, the old game ends,
//! the new one starts the way the old one ran and goes on from that moment,
//! and the same picture is taken again.
//!
//! ```text
//! Built ─ picture ─ save ─ stop ─> in the level ─ load ─ first picture ─ settle ─ picture ─> done
//!                                       │ exit, refused start, BOOT_WAIT
//!                                       └─> GoingBack: the old binary, the same way ─> failed, with why
//! ```
//!
//! Nothing else is put back by hand. The level and its unsaved edits are in the
//! play copy every start writes, the camera is the editor's own, and the
//! live `render.param` values, the sun and the lighting go to every new
//! game Studio starts (`engine::live_pump`). Only the mode is chosen here
//! ([`How`]).
//!
//! The renderer's own process has its restart in [`renderer`].

use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::pair::Request;
use super::{Play, PlayState, launch, picture};
use crate::app::App;
use crate::app::rebuild::{self, End, Part, Phase, Running};

mod moment;
pub(super) mod renderer;
use moment::{Moment, Step};

/// How long a new game may take to show its first picture. A boot is
/// seconds; a machine busy with another build makes it a minute or two.
const BOOT_WAIT: Duration = Duration::from_secs(300);
/// How long after the first picture the one to compare is taken: the
/// camera, the live values and the placements reach the game in it.
const SETTLE: Duration = Duration::from_millis(1500);
/// How many rebuilds' pictures are kept in a session.
const KEPT: u64 = 5;

/// How the game that ran is started again.
#[derive(Clone, Debug)]
enum How {
    /// At rest: the editor's camera on an unmounted simulation.
    AtRest,
    /// `game.start`, a walkthrough, a mission or Forge.
    Ask(Request),
}

/// A restart under way.
#[derive(Debug)]
pub(super) struct Restart {
    how: How,
    /// The document the game was started for.
    document: Option<String>,
    /// [`Play::launches`] before this start: a later one is the new game.
    launches: u32,
    /// When the old game was stopped.
    since: Instant,
    boot_s: Option<f64>,
    first_picture: Option<Instant>,
    before: Option<PathBuf>,
    /// What of the answer is missing, and why.
    note: Option<String>,
    /// Why the new game did not start, once the old binary is tried.
    failed: Option<String>,
    moment: Moment,
    /// The next game is to start: the old one was only being saved, or a
    /// load left the new one half another.
    start_due: bool,
}

impl Play {
    /// The `h2` the next start of the own game runs: the rebuild's, else
    /// the one the Game panel names, else the one found.
    pub(super) fn next_h2(&self, app: &App) -> Option<PathBuf> {
        match app.rebuild.run_instead(Part::Game).filter(|p| p.is_file()) {
            Some(h2) => Some(h2.to_owned()),
            None => launch::find_h2(Some(PathBuf::from(self.h2_path.trim())).as_deref()),
        }
    }

    /// Once a frame: a finished build starts its game, and a starting game
    /// is watched to its picture or its failure.
    pub(super) fn drive_rebuild(&mut self, app: &mut App, now: Instant) {
        if app.rebuild.part() == Part::Renderer {
            return renderer::drive(&mut self.renderer_restart, app, now);
        }
        match app.rebuild.phase() {
            Phase::Built => self.begin_restart(app, now),
            Phase::Restarting | Phase::GoingBack => self.watch_restart(app, now),
            Phase::Idle | Phase::Building | Phase::Cancelling => {}
        }
    }

    fn begin_restart(&mut self, app: &mut App, now: Instant) {
        let left = if self.child.is_none() {
            Some(("No game was running: the next start runs the new build.", Running::None))
        } else if app.pairing.resolver.current().is_some() && app.pairing.resolver.may_stop().is_err() {
            Some(("The World is on a game ick did not start: its own runs the new build at its next start.", Running::Old))
        } else if self.own_document.is_none() {
            // A stage, a film or a package preview.
            Some(("The game does not show the open level: it runs on, and its next start runs the new build.", Running::Old))
        } else {
            None
        };
        app.rebuild.begin_restart();
        if let Some((why, game)) = left {
            app.rebuild.settle(End::Done, Some(why.into()), game, |_| {});
            app.report_rebuild();
            return;
        }
        let how = if app.pairing.walkthrough {
            How::Ask(Request::StartWalkthrough)
        } else if let Some(mission) = app.pairing.mission.clone() {
            How::Ask(Request::StartMission(mission))
        } else if self.own_forge {
            How::Ask(Request::StartOwnForge)
        } else if app.pairing.held && app.pairing.wants_game(app.session.world_rev()) {
            How::AtRest
        } else {
            How::Ask(Request::StartOwn)
        };
        drop_old_pictures(app);
        let (before, note) = match self.keep_picture(app, "before", now) {
            Ok(path) => (Some(path), None),
            Err(why) => (None, Some(format!("No picture from before: {why}."))),
        };
        let moment = self.save_moment(app, now);
        self.restart = Some(Restart {
            how,
            document: app.session.map_name().map(str::to_owned),
            launches: self.launches,
            since: now,
            boot_s: None,
            first_picture: None,
            before,
            note,
            failed: None,
            moment,
            start_due: true,
        });
        if self.moment_saved(now) {
            self.start_again(app, now);
        }
    }

    /// Stop the game and ask for the next one, as [`Restart::how`] says.
    fn start_again(&mut self, app: &mut App, now: Instant) {
        let Some(restart) = &mut self.restart else { return };
        restart.launches = self.launches;
        restart.since = now;
        restart.boot_s = None;
        restart.first_picture = None;
        restart.start_due = false;
        restart.moment.next_game();
        let how = restart.how.clone();
        self.stop_game(app);
        self.link = None;
        self.disconnect(app);
        app.pairing.play_state = PlayState::Idle;
        // The old game's end is no failure of the new one's.
        app.pairing.exited = None;
        app.pairing.start_failure = None;
        app.pairing.restarts = 0;
        self.retrying = None;
        self.rest_due = None;
        match how {
            // `drive_rest` starts it, as it does when a level opens.
            How::AtRest => self.rest_tried = None,
            How::Ask(request) => {
                self.rest_tried = app.session.map_name().map(str::to_owned);
                app.pairing.requests.push(request);
            }
        }
    }

    fn watch_restart(&mut self, app: &mut App, now: Instant) {
        let Some(restart) = &self.restart else {
            app.rebuild.settle(End::Cancelled, None, Running::None, |_| {});
            return;
        };
        let here = app.session.map_name();
        if app.pairing.run.is_stopped(here) {
            return self.end_restart(app, End::Cancelled, Some("The game was stopped before its first picture.".into()), Running::None, None);
        }
        if restart.document.as_deref() != here {
            return self.end_restart(app, End::Cancelled, Some("Another level was opened before the first picture.".into()), Running::New, None);
        }
        if restart.start_due {
            if self.moment_saved(now) {
                self.start_again(app, now);
            }
            return;
        }
        let waited = now.saturating_duration_since(restart.since);
        let failure = app
            .pairing
            .exited
            .as_ref()
            .map(|e| e.why.clone())
            .or_else(|| app.pairing.start_failure.clone())
            .or_else(|| {
                (waited >= BOOT_WAIT && restart.first_picture.is_none())
                    .then(|| format!("It showed no picture in {} s.", BOOT_WAIT.as_secs()))
            });
        if let Some(why) = failure {
            return self.restart_failed(app, why, now);
        }
        let own = self.launches > restart.launches
            && self.child.is_some()
            && self.is_paired()
            && self.endpoint() == self.child_endpoint.as_ref();
        if !own || self.world_cut.waiting() {
            return;
        }
        if let Some(restart) = &mut self.restart {
            restart.boot_s.get_or_insert(waited.as_secs_f64());
        }
        // What the game offers is known once its method list is in, and its
        // picture is opened then (`Play::received_methods`).
        if self.methods.is_none() || !self.moment_settled(now) || self.world_cut.waiting() {
            return;
        }
        let offers = self.has_method(agent_proto::picture::OPEN) || app.pairing.picture.is_some();
        let shown = app.pairing.picture.as_mut().is_some_and(|picture| {
            picture.show(now);
            picture.poll(now);
            picture.frame().is_some_and(|f| self.world_cut.shows(f.present))
        });
        let Some(restart) = &mut self.restart else { return };
        if !offers {
            restart.note = Some("This game offers no picture.".into());
            return self.restarted(app, None);
        }
        if shown {
            restart.first_picture.get_or_insert(now);
        }
        if restart.first_picture.is_some_and(|t| now.saturating_duration_since(t) >= SETTLE) {
            // The old binary's game is the picture from before already.
            let after = if restart.failed.is_some() { None } else { Some(self.keep_picture(app, "after", now)) };
            let after = match after {
                Some(Err(why)) => {
                    if let Some(restart) = &mut self.restart {
                        restart.note = Some(format!("No picture from after: {why}."));
                    }
                    None
                }
                other => other.and_then(Result::ok),
            };
            self.restarted(app, after);
        }
    }

    /// The game is up: the new one, or the old one after a failure.
    fn restarted(&mut self, app: &mut App, after: Option<PathBuf>) {
        let Some(restart) = &self.restart else { return };
        match restart.failed.clone() {
            None => {
                let note = restart.note.clone();
                self.end_restart(app, End::Done, note, Running::New, after);
            }
            Some(why) => {
                let why = format!("{why} The game from before the build runs again.");
                self.end_restart(app, End::StartFailed, Some(why), Running::Old, None);
            }
        }
    }

    /// The new game did not start: the old binary runs again, once.
    fn restart_failed(&mut self, app: &mut App, why: String, now: Instant) {
        let Some(restart) = &mut self.restart else { return };
        if restart.moment.touched() {
            // The old game's state may be what ended it: the same binary
            // is tried once more without.
            restart.moment.give_up(format!("The new game stopped while it went on from the old one's state: {why}"));
            return self.start_again(app, now);
        }
        if let Some(first) = restart.failed.clone() {
            let why = format!("{first} The game from before the build did not start either: {why}");
            return self.none_started(app, why);
        }
        restart.failed = Some(why.clone());
        if app.rebuild.go_back() {
            app.error(format!("Rebuild: the new game did not start: {why}"));
            self.start_again(app, now);
        } else {
            self.none_started(app, why);
        }
    }

    /// Neither game starts: nothing is tried again until **Restart game**.
    fn none_started(&mut self, app: &mut App, why: String) {
        self.rest_due = None;
        self.rest_tried = app.session.map_name().map(str::to_owned);
        app.pairing.start_failure = Some(why.clone());
        self.end_restart(app, End::StartFailed, Some(why), Running::None, None);
    }

    fn end_restart(&mut self, app: &mut App, end: End, why: Option<String>, game: Running, after: Option<PathBuf>) {
        let restart = self.restart.take();
        app.rebuild.settle(end, why, game, |o| {
            let Some(r) = restart else { return };
            // The numbers are the new game's, never the old one's return.
            if r.failed.is_none() {
                o.boot_s = r.boot_s;
                o.first_picture_s = r.first_picture.map(|t| t.saturating_duration_since(r.since).as_secs_f64());
            }
            o.before = r.before;
            o.moment = match r.moment.step {
                _ if game == Running::None || end == End::Cancelled => None,
                Step::Held(tick) => Some(rebuild::Moment::Held(tick)),
                Step::Fresh(why) => Some(rebuild::Moment::Fresh(why)),
                Step::Saving(_) | Step::Ready | Step::Loading(_) => None,
            };
            o.after = after;
        });
        app.report_rebuild();
    }

    /// The World's picture now, as a PNG.
    fn keep_picture(&self, app: &mut App, which: &str, now: Instant) -> Result<PathBuf, String> {
        let out = app.rebuild.picture_path(app.rebuild.id(), which);
        write_picture(app.pairing.picture.as_mut().ok_or("the game shows none")?, out, now)
    }
}

/// The picture's newest frame, as a PNG at `out`.
fn write_picture(picture: &mut picture::Picture, out: PathBuf, now: Instant) -> Result<PathBuf, String> {
    let frame = picture.snapshot(now).ok_or("none is drawn yet")?;
    if frame.rgba.is_empty() {
        return Err("its pixels did not read".into());
    }
    crate::headless::write_png(&out, &frame.rgba, frame.width, frame.height).map_err(|e| format!("{e:#}"))?;
    Ok(out)
}

/// The pictures of the rebuild [`KEPT`] before this one.
fn drop_old_pictures(app: &App) {
    if let Some(old) = app.rebuild.id().checked_sub(KEPT) {
        for which in ["before", "after"] {
            let _ = std::fs::remove_file(app.rebuild.picture_path(old, which));
        }
    }
}

#[cfg(all(test, unix))]
mod moment_tests;
#[cfg(all(test, unix))]
mod renderer_tests;
#[cfg(all(test, unix))]
pub(super) mod tests;
