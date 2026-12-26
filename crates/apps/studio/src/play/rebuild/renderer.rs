//! The renderer's own process started again from a new build
//! (docs/apps/studio/level-view.md, "Rebuilding the renderer"). The game is
//! left alone: only `level-view` ends, and the new one opens the same level
//! at the same camera, with the edits, as any start of it does.
//!
//! ```text
//! Built ─ picture ─ stop ─> first picture ─> the whole level ─ picture ─> done
//!                    │ an end, a level it cannot open, BOOT_WAIT
//!                    └─> GoingBack: the old binary ─> failed, with why
//! ```

use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::{BOOT_WAIT, drop_old_pictures, write_picture};
use crate::app::App;
use crate::app::rebuild::{End, Phase, Running};

/// How long the old process may take to draw the picture from before: it
/// may have been asleep behind the game's.
const BEFORE_WAIT: Duration = Duration::from_secs(5);
/// How long after its first picture the new one may take to have the whole
/// level up and settled.
const WHOLE_WAIT: Duration = Duration::from_secs(120);

/// A restart under way.
#[derive(Debug)]
pub(in crate::play) struct Restart {
    /// The level it is for (`Session::world_rev`).
    world: u64,
    /// When the old process was stopped, or while it still runs, when its
    /// last picture was asked for.
    since: Instant,
    stopped: bool,
    boot_s: Option<f64>,
    first_picture: Option<Instant>,
    before: Option<PathBuf>,
    /// What of the answer is missing, and why.
    note: Option<String>,
    /// Why the new one did not start, once the old binary is tried.
    failed: Option<String>,
}

/// Once a frame, with a rebuild of the renderer.
pub(in crate::play) fn drive(restart: &mut Option<Restart>, app: &mut App, now: Instant) {
    match app.rebuild.phase() {
        Phase::Built => begin(restart, app, now),
        Phase::Restarting | Phase::GoingBack => watch(restart, app, now),
        Phase::Idle | Phase::Building | Phase::Cancelling => {}
    }
}

fn begin(restart: &mut Option<Restart>, app: &mut App, now: Instant) {
    app.rebuild.begin_restart();
    if !app.pairing.level_view.enabled || app.session.source().is_none() {
        let why = "No level is open: the next one is drawn by the new build.";
        app.rebuild.settle(End::Done, Some(why.into()), Running::None, |_| {});
        app.report_rebuild();
        return;
    }
    drop_old_pictures(app);
    *restart = Some(Restart {
        world: app.session.world_rev(),
        since: now,
        stopped: false,
        boot_s: None,
        first_picture: None,
        before: None,
        note: None,
        failed: None,
    });
}

fn watch(restart: &mut Option<Restart>, app: &mut App, now: Instant) {
    let Some(r) = restart else {
        app.rebuild.settle(End::Cancelled, None, Running::None, |_| {});
        return;
    };
    // The process draws for a reader, whatever the World shows.
    if let Some(picture) = app.pairing.level_view.picture_mut() {
        picture.poll(now);
    }
    let waited = now.saturating_duration_since(r.since);
    if app.session.source().is_none() || app.session.world_rev() != r.world {
        let running = if app.session.source().is_none() { Running::None } else { Running::New };
        if !r.stopped {
            app.pairing.level_view.restart();
        }
        let why = "Another level was opened before the whole picture.";
        return end(restart, app, End::Cancelled, Some(why.into()), running, None);
    }
    let view = &app.pairing.level_view;
    let shows = view.shows(r.world);
    if !r.stopped {
        if view.is_running() && view.failure().is_none() && view.catching_up(r.world) && waited < BEFORE_WAIT {
            return;
        }
        match keep(app, "before", now) {
            Ok(path) => r.before = Some(path),
            Err(why) => r.note = Some(format!("No picture from before: {why}.")),
        }
        r.stopped = true;
        r.since = now;
        app.pairing.level_view.restart();
        return;
    }
    let failure = view.restart_failure().map(str::to_owned).or_else(|| {
        (waited >= BOOT_WAIT && r.first_picture.is_none())
            .then(|| format!("It drew no picture in {} s.", BOOT_WAIT.as_secs()))
    });
    if let Some(why) = failure {
        return failed(restart, app, why, now);
    }
    if view.is_connected() {
        r.boot_s.get_or_insert(waited.as_secs_f64());
    }
    if !shows {
        return;
    }
    let first = *r.first_picture.get_or_insert(now);
    if let Some(why) = &r.failed {
        let why = format!("{why} The renderer from before the build runs again.");
        return end(restart, app, End::StartFailed, Some(why), Running::Old, None);
    }
    let late = now.saturating_duration_since(first) >= WHOLE_WAIT;
    if view.catching_up(r.world) && !late {
        return;
    }
    if late {
        r.note = Some(format!("The level was not whole after {} s: the picture is of what there was.", WHOLE_WAIT.as_secs()));
    }
    let after = match keep(app, "after", now) {
        Ok(path) => Some(path),
        Err(why) => {
            r.note = Some(format!("No picture from after: {why}."));
            None
        }
    };
    let note = r.note.clone();
    end(restart, app, End::Done, note, Running::New, after);
}

/// The new process gives no picture: the old binary runs again, once.
fn failed(restart: &mut Option<Restart>, app: &mut App, why: String, now: Instant) {
    let Some(r) = restart else { return };
    if let Some(first) = &r.failed {
        let why = format!("{first} The renderer from before the build did not start either: {why}");
        return end(restart, app, End::StartFailed, Some(why), Running::None, None);
    }
    if !app.rebuild.go_back() {
        return end(restart, app, End::StartFailed, Some(why), Running::None, None);
    }
    app.error(format!("Rebuild: the new renderer did not start: {why}"));
    r.failed = Some(why);
    (r.since, r.boot_s, r.first_picture) = (now, None, None);
    app.pairing.level_view.restart();
}

fn end(restart: &mut Option<Restart>, app: &mut App, end: End, why: Option<String>, running: Running, after: Option<PathBuf>) {
    let restart = restart.take();
    app.rebuild.settle(end, why, running, |o| {
        let Some(r) = restart else { return };
        // The numbers are the new process's, never the old one's return.
        if r.failed.is_none() {
            o.boot_s = r.boot_s;
            o.first_picture_s = r.first_picture.map(|t| t.saturating_duration_since(r.since).as_secs_f64());
        }
        o.before = r.before;
        o.after = after;
    });
    app.report_rebuild();
}

/// The renderer's picture now, as a PNG.
fn keep(app: &mut App, which: &str, now: Instant) -> Result<PathBuf, String> {
    let out = app.rebuild.picture_path(app.rebuild.id(), which);
    write_picture(app.pairing.level_view.picture_mut().ok_or("the renderer shows none")?, out, now)
}
