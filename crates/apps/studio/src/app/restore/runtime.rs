use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{App, HeldSession, RUNNING, SafeStart, history, store};

#[derive(Default)]
pub(crate) struct RestartState {
    prior: Option<RunMarker>,
    owns_marker: bool,
    pending: Option<Pending>,
    history: Option<(Value, Instant)>,
    started: Option<Instant>,
    report: Value,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) struct RunMarker {
    pub(super) pid: u32,
    #[serde(default)]
    pub(super) record: Option<u64>,
    #[serde(default)]
    pub(super) failures: u8,
}

struct Pending {
    record: Value,
    read_started: Option<Instant>,
    generation: Option<u64>,
    focus: bool,
}

impl App {
    pub(super) fn restart_marker(&mut self, prior: Option<RunMarker>, owns_marker: bool) {
        self.frame.restart.prior = prior;
        self.frame.restart.owns_marker = owns_marker;
    }

    /// The window can save periodic checkpoints only while it owns the run.
    pub fn owns_workspace(&self) -> bool {
        self.frame.restart.owns_marker
    }

    pub fn workspace_can_write(&self) -> bool {
        !self.holding_session()
    }

    pub fn checkpoint_available(&self) -> bool {
        self.workspace_can_write() && !self.restart_working()
    }

    /// Choose a workspace before the window is created. The marker names
    /// the attempted record so repeated failures open Home with it held.
    pub fn read_window_restart(&mut self, handoff: Option<&Path>, ordinary: bool) -> Option<Value> {
        let prior = self.frame.restart.prior;
        let interrupted = prior.is_some();
        let found = match handoff {
            Some(path) => {
                let read = std::fs::read(path)
                    .map_err(|why| why.to_string())
                    .and_then(|bytes| store::decode(&bytes));
                match read {
                    Ok(snapshot) => {
                        let _ = std::fs::remove_file(path);
                        Some(snapshot)
                    }
                    Err(why) => {
                        self.notice(format!("Restart: {} was skipped ({why})", path.display()));
                        (ordinary || self.owns_workspace())
                            .then(|| self.read_session())
                            .flatten()
                    }
                }
            }
            None if ordinary => self.read_session(),
            None => None,
        };
        let Some(mut found) = found else {
            if interrupted && ordinary {
                self.notice(
                    "Studio closed unexpectedly. There is no workspace checkpoint to reopen.",
                );
            }
            self.frame.safe_start = None;
            return None;
        };
        if handoff.is_none() && !interrupted && !self.frame.start_hidden {
            self.frame.held_session = Some(HeldSession {
                snapshot: found,
                continuing: false,
                failed: None,
            });
            self.show_home();
            return None;
        }
        let hash = crate::restart_record::fingerprint(found.to_string().as_bytes());
        let failures = if interrupted {
            prior
                .filter(|old| old.record == Some(hash))
                .map_or(1, |old| old.failures.saturating_add(1))
        } else {
            0
        };
        if failures >= 2 {
            self.notice("Studio closed unexpectedly twice with this workspace. The workspace is held on Home.");
            self.frame.safe_start = Some(SafeStart { held: true });
            self.frame.held_session = Some(HeldSession {
                snapshot: found,
                continuing: false,
                failed: None,
            });
            self.show_home();
            return None;
        }
        if interrupted {
            self.notice("Studio closed unexpectedly. Reopening its workspace checkpoint.");
        }
        if self.owns_workspace() {
            let marker = RunMarker {
                pid: std::process::id(),
                record: Some(hash),
                failures,
            };
            if let Err(why) = content::store::write_atomic(
                &self.session_dir().join(RUNNING),
                json!(marker).to_string().as_bytes(),
            ) {
                self.notice(format!(
                    "Restart: the run marker could not be saved ({why})"
                ));
            }
        }
        self.frame.safe_start = None;
        // A clean quit only has a workspace. A handoff or an interrupted
        // run can also have the exact Strings draft and its edit history.
        if (handoff.is_some() || interrupted) && !found["string_drafts"].is_null() {
            let then = Instant::now();
            let result = self.restore_restart_string_drafts(&found["string_drafts"], interrupted);
            let drafts = match result {
                Ok(count) => json!({"restored": count}),
                Err(why) => {
                    self.notice(format!("Restart: Strings drafts were skipped ({why})"));
                    json!({"skipped": why})
                }
            };
            found["draft_report"] = json!({"ms": elapsed_ms(then), "result": drafts});
        }
        Some(found)
    }

    pub fn held_window_record(&self) -> Option<&Value> {
        if self.frame.safe_start.is_some() {
            return None;
        }
        self.frame.held_session.as_ref()?.snapshot.get("window")
    }

    /// Apply layout before presenting any frame. The first draw can name
    /// the saved page even while its data and the other tabs are loading.
    pub fn prepare_window_restart(&mut self, record: Value, started: Instant) {
        self.restore_layout(&record);
        let draft_report = record.get("draft_report").cloned();
        self.frame.restart.report = json!({
            "from_pid": record["from_pid"],
            "state": "opening",
            "parts": {"layout": {"at_ms": elapsed_ms(started)}}
        });
        if let Some(report) = draft_report {
            self.frame.restart.report["parts"]["strings"] = report;
        }
        self.frame.restart.started = Some(started);
        self.frame.restart.pending = Some(Pending {
            record,
            read_started: None,
            generation: None,
            focus: true,
        });
    }

    /// The document loads start after the first frame has been attempted.
    pub fn start_window_restart(&mut self) {
        let Some(mut opening) = self.frame.restart.pending.take() else {
            return;
        };
        if opening.read_started.is_none() {
            opening.read_started = Some(Instant::now());
            if opening.focus {
                self.open_saved_workspace(&opening.record);
                opening.generation = Some(self.loads.generation());
            }
        }
        self.frame.restart.pending = Some(opening);
    }

    /// The user used the window. Deferred records must not change its focus
    /// or overwrite interactive state from this point.
    pub fn restart_user_input(&mut self) {
        if let Some(opening) = &mut self.frame.restart.pending {
            opening.focus = false;
        }
        if self.frame.restart.history.take().is_some() {
            self.report_restart("history", json!({"skipped": "input"}), Instant::now());
        }
    }

    /// A source prepared during restart can start another source or its
    /// level. Keep the restart attached to that same chain of reads.
    pub(in crate::app) fn restore_source_advanced(&mut self) {
        if let Some(opening) = &mut self.frame.restart.pending {
            opening.generation = Some(self.loads.generation());
        }
    }

    pub(in crate::app) fn restart_load_keeps_focus(&self) -> bool {
        self.frame.restart.pending.as_ref().is_some_and(|opening| {
            !opening.focus && opening.generation == Some(self.loads.generation())
        })
    }

    pub fn restart_opening(&self) -> Option<&str> {
        let opening = self.frame.restart.pending.as_ref().filter(|p| p.focus)?;
        Some(
            opening.record["documents"]["front_title"]
                .as_str()
                .unwrap_or("Workspace"),
        )
    }

    pub fn restart_working(&self) -> bool {
        self.frame.restart.pending.is_some() || self.frame.restart.history.is_some()
    }

    /// A frame has made it to the surface. Report the first visible frame
    /// and the first visible frame after the document handoff separately.
    pub fn restart_frame_presented(&mut self) {
        if let Some(started) = self.frame.restart.started {
            let report = &mut self.frame.restart.report;
            if report["first_frame_ms"].is_null() {
                report["first_frame_ms"] = json!(elapsed_ms(started));
            }
            if self.frame.restart.pending.is_none() && report["usable_frame_ms"].is_null() {
                report["usable_frame_ms"] = json!(elapsed_ms(started));
            }
        }
    }

    pub fn report_restart(&mut self, name: &str, result: Value, started: Instant) {
        if let Some(boot) = self.frame.restart.started {
            self.frame.restart.report["parts"][name] = json!({
                "ms": elapsed_ms(started), "at_ms": elapsed_ms(boot), "result": result,
            });
        }
    }

    /// Called between frames, after the level worker has had its turn.
    /// The returned view record is for the window's ImGui state.
    pub fn poll_window_restart(&mut self) -> Option<Value> {
        let mut views = None;
        if !self.loads.busy()
            && self
                .frame
                .restart
                .pending
                .as_ref()
                .is_some_and(|p| p.read_started.is_some())
            && let Some(opening) = self.frame.restart.pending.take()
        {
            let superseded = opening.generation != Some(self.loads.generation());
            let record = &opening.record;
            let level = if superseded {
                json!({"skipped": "input"})
            } else if self.same_restored_level(record) {
                json!({"map": self.loaded_map(), "halo1_map": self.loaded_halo1(), "package": self.opened_package()})
            } else {
                json!({"skipped": record["package"].as_str().or(record["map"].as_str()).or(record["halo1_map"].as_str())})
            };
            self.report_restart(
                "level",
                level,
                opening.read_started.unwrap_or_else(Instant::now),
            );
            if !superseded {
                if opening.focus {
                    self.restore_layout(record);
                    views = record.get("views").cloned();
                    if !record["history"].is_null() {
                        self.frame.restart.history =
                            Some((record["history"].clone(), Instant::now()));
                    }
                }
                self.finish_workspace(record, opening.focus);
                if opening.focus {
                    self.start_on_home();
                }
            }
            self.frame.restart.report["state"] = json!(if opening.focus {
                "opened"
            } else {
                "interrupted"
            });
        }
        self.poll_restart_history();
        views
    }

    fn poll_restart_history(&mut self) {
        if let Some((record, then)) = self.frame.restart.history.take() {
            let Some(result) = history::restore(self, &record) else {
                self.frame.restart.history = Some((record, then));
                return;
            };
            let result = match result {
                Ok(history) => history,
                Err(why) => {
                    self.notice(format!("Restart: {why}"));
                    json!({"skipped": why})
                }
            };
            self.report_restart("history", result, then);
        }
    }

    pub fn restart_needs_view_observation(&self) -> bool {
        let views = &self.frame.restart.report["parts"]["views"]["result"];
        views["installed"].as_bool() == Some(true) && views["first_draw"].is_null()
    }

    pub fn restart_view_observed(&mut self, observed: Value) {
        self.frame.restart.report["parts"]["views"]["result"]["first_draw"] = observed;
    }

    pub fn restart_status(&self) -> Value {
        let mut report = self.frame.restart.report.clone();
        if report.is_null() {
            report = json!({"state": "idle"});
        }
        report["pending"] = json!(self.restart_working());
        report
    }

    /// Keep a still-opening workspace intact on a close or restart.
    pub fn checkpoint_snapshot(&self) -> Value {
        let mut snapshot = self
            .frame
            .restart
            .pending
            .as_ref()
            .filter(|p| p.focus)
            .map_or_else(|| self.restore_snapshot(), |p| p.record.clone());
        if let Some((history, _)) = &self.frame.restart.history {
            snapshot["history"] = history.clone();
        }
        snapshot
    }
}

fn elapsed_ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Action;
    use crate::app::world_tool::WorldTool;
    use scenario_edit::{BlockKind, fixture};

    fn new_app(data: &Path) -> App {
        let mut app = App::new();
        app.set_data_root(data.join("data"));
        app.frame.start_hidden = true;
        app
    }

    fn open_alpha(data: &Path) -> App {
        std::fs::write(data.join("alpha.map"), fixture::fixture()).unwrap();
        let mut app = new_app(data);
        app.dispatch(Action::OpenSource(data.to_owned()));
        app.dispatch(Action::SelectMap("alpha".into()));
        assert_eq!(app.loaded_map(), Some("alpha"));
        app
    }

    fn resume(app: &mut App, record: Value) {
        app.prepare_window_restart(record, Instant::now());
        assert!(app.restart_opening().is_some());
        app.restart_frame_presented();
        app.start_window_restart();
        app.poll_window_restart();
        app.restart_frame_presented();
    }

    #[test]
    fn ten_restarts_keep_the_world_camera_and_placement() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = open_alpha(dir.path());
        let target = (BlockKind::NetgameFlags, 0);
        first.dispatch(Action::Select(Some(target)));
        first.take_world_tool(WorldTool::Move).unwrap();
        first.set_camera_fov(81.0);
        first.session.camera_mut().target = [9.0, 7.0, 5.0];
        first.session.camera_mut().pitch = 0.125;
        let camera = *first.session.camera();
        let mut saved = first.restore_snapshot();
        let world = saved["world"].clone();
        assert_eq!(world["selection"].as_array().unwrap().len(), 1);
        drop(first);

        for _ in 0..10 {
            let bytes = crate::restart_record::seal(&saved).to_string();
            let mut next = new_app(dir.path());
            resume(&mut next, store::decode(bytes.as_bytes()).unwrap());
            next.sync_bench();
            assert_eq!(next.session.selection(), [target]);
            assert_eq!(*next.session.camera(), camera);
            assert_eq!(next.world_tool(), WorldTool::Move);
            assert_eq!(next.camera_fov(), 81.0);
            let report = next.restart_status();
            assert_eq!(report["pending"], false);
            assert!(report["first_frame_ms"].as_f64().is_some());
            assert!(report["usable_frame_ms"].as_f64().is_some());
            assert_eq!(
                report["parts"]["world"]["result"]["selection"],
                world["selection"]
            );
            saved = next.restore_snapshot();
            assert_eq!(saved["world"], world);
        }
    }

    #[test]
    fn a_missing_map_cannot_apply_its_world_record() {
        let dir = tempfile::tempdir().unwrap();
        let first = open_alpha(dir.path());
        let record = first.restore_snapshot();
        drop(first);
        std::fs::remove_file(dir.path().join("alpha.map")).unwrap();
        let mut next = new_app(dir.path());
        resume(&mut next, record);
        assert!(next.loaded_map().is_none());
        let report = next.restart_status();
        assert_eq!(report["parts"]["level"]["result"]["skipped"], "alpha");
        assert!(report["parts"]["world"]["result"].is_null());
    }

    #[test]
    fn input_before_a_deferred_open_keeps_the_live_page_in_front() {
        let dir = tempfile::tempdir().unwrap();
        let first = open_alpha(dir.path());
        let mut next = new_app(dir.path());
        next.prepare_window_restart(first.restore_snapshot(), Instant::now());
        next.restart_user_input();
        next.open_page("settings").unwrap();
        next.start_window_restart();
        next.poll_window_restart();
        assert_eq!(next.page_key(next.front_page()), "settings");
        assert!(next.loaded_map().is_none());
        assert_eq!(next.restart_status()["state"], "interrupted");
    }

    #[test]
    fn the_restore_worker_cannot_leave_home_after_the_user_picks_it() {
        let dir = tempfile::tempdir().unwrap();
        let first = open_alpha(dir.path());
        let mut next = new_app(dir.path());
        next.loads.background = true;
        next.prepare_window_restart(first.restore_snapshot(), Instant::now());
        next.start_window_restart();
        assert!(next.loads.busy());
        next.restart_user_input();
        next.dispatch(Action::ShowHome);
        next.wait_loads();
        next.poll_window_restart();
        next.sync_bench();
        assert_eq!(next.loaded_map(), Some("alpha"));
        assert!(next.home_front());
    }

    #[test]
    fn the_same_checkpoint_is_held_after_two_unclean_runs() {
        let dir = tempfile::tempdir().unwrap();
        let first = new_app(dir.path());
        first.save_session_snapshot().unwrap();
        drop(first);

        for _ in 0..2 {
            let mut next = new_app(dir.path());
            next.begin_run(true);
            assert!(next.read_window_restart(None, true).is_some());
            // Simulate exit without clearing the marker.
        }
        let mut safe = new_app(dir.path());
        safe.begin_run(true);
        assert!(safe.read_window_restart(None, true).is_none());
        assert!(safe.frame.safe_start.as_ref().is_some_and(|s| s.held));
        assert!(safe.home_front());
        safe.end_run();
    }
}
