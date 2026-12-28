use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{App, HeldSession, RUNNING, SafeStart, history, store};
use crate::app::frame::Chain;
use crate::app::shell::{LinkPage, Page};

#[derive(Default)]
pub(crate) struct RestartState {
    prior: Option<RunMarker>,
    owns_marker: bool,
    pending: Option<Pending>,
    history: Option<(Value, Instant)>,
    started: Option<Instant>,
    report: Value,
    /// The record read is for an ordinary start: Home comes in front of it.
    behind_home: bool,
    /// The pages a start opened behind Home, for its Carry on, for as long
    /// as Home stays in front of them.
    was: Option<Chain>,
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
    /// Home is in front of what opens.
    behind_home: bool,
    /// The person has used the window since.
    used: bool,
}

impl Pending {
    /// Its record is still the whole of what was open.
    fn waits(&self, home_front: bool) -> bool {
        self.focus && (!self.behind_home || home_front)
    }
}

#[cfg_attr(test, heard_macro::heard)]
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

    /// Choose a workspace before the window is created. Every start opens
    /// on Home with what was open behind it, but a restart the person asked
    /// for (`handoff`) puts them back where they were. The marker names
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
        let gone = found["source"].as_str().is_some_and(|source| !Path::new(source).exists());
        if handoff.is_none() && (gone || !found.is_object()) {
            // Home says what is missing, with the workspace held.
            self.frame.safe_start = None;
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
        self.frame.restart.behind_home = handoff.is_none();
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
        let behind_home = std::mem::take(&mut self.frame.restart.behind_home);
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
            behind_home,
            used: false,
        });
        if behind_home {
            self.show_home();
        }
    }

    /// The document loads start after the first frame has been attempted.
    pub fn start_window_restart(&mut self) {
        let home = self.home_front();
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
        // A level read at once came in front of it.
        if opening.behind_home && opening.waits(home) {
            self.show_home();
        }
        self.frame.restart.pending = Some(opening);
    }

    /// The user used the window. Deferred records must not change its focus
    /// or overwrite interactive state from this point. On the Home a start
    /// opens on, the tabs still come back behind it.
    pub fn restart_user_input(&mut self) {
        let home = self.home_front();
        if let Some(opening) = &mut self.frame.restart.pending {
            opening.used = true;
            opening.focus = opening.behind_home && opening.waits(home);
        }
        if home && self.frame.restart.was.is_some() {
            return;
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
            (!opening.focus || opening.behind_home) && opening.generation == Some(self.loads.generation())
        })
    }

    /// The page the window will show once it has opened, by its title.
    pub fn restart_opening(&self) -> Option<&str> {
        let opening = self.frame.restart.pending.as_ref().filter(|p| p.focus && !p.behind_home)?;
        Some(
            opening.record["documents"]["front_title"]
                .as_str()
                .unwrap_or("Workspace"),
        )
    }

    /// What was open last is still on its way, so its record stands for it.
    pub fn restart_record_waits(&self) -> bool {
        self.frame.restart.pending.as_ref().is_some_and(|p| p.waits(self.home_front()))
    }

    /// A start opened Home in front of a page that is still there.
    pub(crate) fn was_in_front(&self) -> bool {
        self.frame.restart.was.as_ref().is_some_and(|chain| chain.current().is_some())
    }

    /// Home's Carry on: the page that was in front when ick was last open,
    /// or what is open behind Home.
    pub(crate) fn back_from_home(&mut self) {
        self.leave_home();
        let Some(chain) = self.frame.restart.was.take() else { return };
        let open = chain.current().is_none_or(|link| {
            LinkPage::of(&link.address).is_none_or(|page| self.strip_pages().contains(&Page::Link(page)))
        });
        if open {
            self.frame.chain = chain;
        }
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
        let home = self.home_front();
        if !home {
            self.frame.restart.was = None;
        }
        if !self.loads.busy()
            && self
                .frame
                .restart
                .pending
                .as_ref()
                .is_some_and(|p| p.read_started.is_some())
            && let Some(mut opening) = self.frame.restart.pending.take()
        {
            opening.focus = opening.waits(home);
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
                    // A pane folded on Home while this opened stays so.
                    if !opening.used {
                        self.restore_layout(record);
                    }
                    views = record.get("views").cloned();
                    if !record["history"].is_null() {
                        self.frame.restart.history =
                            Some((record["history"].clone(), Instant::now()));
                    }
                }
                self.finish_workspace(record, opening.focus);
                if opening.focus && opening.behind_home {
                    // Left on Home, there is only what was behind it.
                    self.leave_home();
                    self.frame.restart.was = Some(self.frame.chain.clone());
                    self.show_home();
                } else if opening.focus {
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
        let home = self.home_front();
        let mut snapshot = self
            .frame
            .restart
            .pending
            .as_ref()
            .filter(|p| p.waits(home))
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

    /// ick opened on what `first` left, as a window opens it.
    fn launch(first: App, data: &Path, handoff: bool, background: bool) -> App {
        first.save_session_snapshot().unwrap();
        let path = data.join("handoff.json");
        if handoff {
            std::fs::write(&path, crate::restart_record::seal(&first.checkpoint_snapshot()).to_string()).unwrap();
        }
        drop(first);
        let mut next = new_app(data);
        next.begin_run(true);
        next.loads.background = background;
        let record = next.read_window_restart(handoff.then_some(path.as_path()), true).expect("a workspace");
        next.prepare_window_restart(record, Instant::now());
        next
    }

    fn land(app: &mut App) {
        app.start_window_restart();
        app.wait_loads();
        app.poll_window_restart();
        app.sync_bench();
        assert!(!app.restart_status()["pending"].as_bool().unwrap());
    }

    #[test]
    fn a_start_opens_on_home_with_what_was_open_behind_it() {
        for background in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut first = open_alpha(dir.path());
            first.open_page("settings").unwrap();
            assert!(!first.home_front());
            let mut next = launch(first, dir.path(), false, background);
            assert!(next.home_front(), "from the first frame");
            assert!(next.restart_opening().is_none(), "the title is Home's");
            assert!(next.restart_record_waits());
            assert_eq!(next.checkpoint_snapshot()["map"], "alpha", "a close now loses nothing");
            land(&mut next);
            assert!(next.home_front());
            assert_eq!(next.loaded_map(), Some("alpha"));
            let pages: Vec<_> = next.strip_pages().into_iter().map(|page| next.page_key(page)).collect();
            assert!(["world", "settings"].iter().all(|key| pages.iter().any(|page| page == key)), "{pages:?}");
            // Carry on goes to the page that was in front, once.
            assert!(next.was_in_front());
            next.back_from_home();
            assert_eq!(next.page_key(next.front_page()), "settings");
            next.dispatch(Action::ShowHome);
            next.back_from_home();
            assert_eq!(next.front_page(), crate::app::shell::Page::World);
            next.end_run();
        }
    }

    #[test]
    fn a_restart_asked_for_goes_back_to_where_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let mut next = launch(open_alpha(dir.path()), dir.path(), true, true);
        assert!(next.restart_opening().is_some());
        land(&mut next);
        assert!(!next.home_front());
        assert_eq!(next.front_page(), crate::app::shell::Page::World);
        assert_eq!(next.loaded_map(), Some("alpha"));
    }

    #[test]
    fn a_start_after_a_crash_opens_on_home_too() {
        let dir = tempfile::tempdir().unwrap();
        let first = open_alpha(dir.path());
        let mut crashed = new_app(dir.path());
        crashed.begin_run(true);
        drop(crashed);
        let mut next = launch(first, dir.path(), false, true);
        land(&mut next);
        assert!(next.home_front());
        assert_eq!(next.loaded_map(), Some("alpha"));
    }

    #[test]
    fn using_home_while_the_rest_opens_keeps_the_tabs_and_a_page_picked_stays_in_front() {
        let dir = tempfile::tempdir().unwrap();
        let mut next = launch(open_alpha(dir.path()), dir.path(), false, true);
        next.start_window_restart();
        // A press on Home, and a pane unfolded there by hand.
        next.restart_user_input();
        next.frame.panes.take_out(crate::app::panes::HOME, crate::app::panes::Place::Left);
        next.wait_loads();
        next.poll_window_restart();
        assert!(next.home_front());
        assert_eq!(next.restart_status()["state"], "opened");
        assert!(next.frame.panes.layout(crate::app::panes::HOME).away.is_empty(), "the pane stays as it was put");

        let dir = tempfile::tempdir().unwrap();
        let mut next = launch(open_alpha(dir.path()), dir.path(), false, true);
        next.start_window_restart();
        next.open_page("settings").unwrap();
        next.wait_loads();
        next.poll_window_restart();
        next.sync_bench();
        assert_eq!(next.page_key(next.front_page()), "settings", "Home does not come back over it");
        assert_eq!(next.loaded_map(), Some("alpha"));
    }

    #[test]
    fn a_workspace_whose_source_is_gone_is_held_for_home_to_say_so() {
        let dir = tempfile::tempdir().unwrap();
        let first = new_app(dir.path());
        first.save_session_snapshot().unwrap();
        let path = first.session_dir().join(crate::app::restore::SESSION);
        let mut record = first.restore_snapshot();
        record["source"] = json!(dir.path().join("gone.iso"));
        record["map"] = json!("lockout");
        std::fs::write(path, record.to_string()).unwrap();
        let mut next = new_app(dir.path());
        assert!(next.read_window_restart(None, true).is_none());
        assert!(next.home_front());
        assert!(!next.continue_check().expect("held").ok());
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
