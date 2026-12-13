//! Prepare the automatic World launch without blocking Studio on map I/O.
//! The worker only owns a private file. A manual launch, an attachment or a
//! different document can supersede it without touching the live override.
use super::{Play, launch, setup, warm::PlayState};
use crate::App;
use scenario_edit::{MapSource, save::PreviewSnapshot};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc,
};
use std::time::SystemTime;

type Stamp = Option<(u64, SystemTime)>;

fn stamp(source: &MapSource) -> Stamp {
    if source.bytes.is_some() {
        return None;
    }
    let meta = source.path.metadata().ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

pub(super) struct Pending {
    world: u64,
    source: MapSource,
    stamp: Stamp,
    snapshot: Arc<PreviewSnapshot>,
    receiver: mpsc::Receiver<Result<Ready, String>>,
}

pub(super) struct Ready(PathBuf);

impl Drop for Ready {
    fn drop(&mut self) {
        // The file is either private or has already moved into place.
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Ready {
    pub(super) fn publish(self, path: &Path) -> Result<(), String> {
        std::fs::rename(&self.0, path).map_err(|e| format!("Publishing {}: {e}", path.display()))
    }
}

impl Pending {
    fn start(app: &App, root: PathBuf) -> Result<Self, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let source = app.session.source().ok_or("no map source")?.clone();
        let snapshot = Arc::new(PreviewSnapshot::new(
            app.session.scenario().ok_or("open a scenario first")?,
        ));
        let (send, receiver) = mpsc::sync_channel(1);
        let pending = Self {
            world: app.session.world_rev(),
            stamp: stamp(&source),
            source: source.clone(),
            snapshot: snapshot.clone(),
            receiver,
        };
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        std::thread::Builder::new()
            .name("Studio play copy".into())
            .spawn(move || {
                let out = root.join(format!("preparing-{serial}.map"));
                let result = std::fs::create_dir_all(&root)
                    .map_err(|e| e.to_string())
                    .and_then(|()| snapshot.write(&source, &out).map_err(|e| e.to_string()))
                    .map(|_| Ready(out));
                let _ = send.send(result);
            })
            .map_err(|e| format!("Starting the play copy: {e}"))?;
        Ok(pending)
    }

    // Called once at completion. A selection or camera move leaves the
    // snapshot alone, while geometry, tag, area and placement edits count.
    fn matches(&self, app: &App) -> bool {
        app.session.world_rev() == self.world
            && app.session.source().is_some_and(|source| {
                source.path == self.source.path
                    && source.region == self.source.region
                    && match (&source.bytes, &self.source.bytes) {
                        (None, None) => true,
                        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                        _ => false,
                    }
            })
            && stamp(&self.source) == self.stamp
            && app
                .session
                .scenario()
                .is_some_and(|s| PreviewSnapshot::new(s) == *self.snapshot)
    }
}

impl Play {
    fn needs_rest_copy(&self, app: &App) -> bool {
        app.pairing.live_world
            && app.pairing.play_state == PlayState::Idle
            && self.child.is_none()
            && !self.link_open()
            && !self.is_paired()
            && self.rest_tried.is_some()
            && self.rest_tried.as_deref() == app.session.map_name()
    }

    pub(super) fn begin_rest_copy(&mut self, app: &mut App) {
        if !self.needs_rest_copy(app) || self.rest_copy.is_some() {
            return;
        }
        // The game's store builds foreign sandboxes itself. Preparing the
        // native bytes for those would throw away a whole map write.
        if setup::current(app).sandbox != setup::Sandbox::Native {
            self.start_prepared(app, Ok(None));
            return;
        }
        match Pending::start(app, launch::scratch()) {
            Ok(copy) => self.rest_copy = Some(copy),
            Err(why) => self.start_prepared(app, Err(why)),
        }
    }

    pub(super) fn poll_rest_copy(&mut self, app: &mut App) {
        let Some(copy) = self.rest_copy.take() else { return };
        if !self.needs_rest_copy(app) {
            // The copy goes unused. drive_rest asks again once the World can
            // rest: after an attach ends, live_world returns or a played game
            // goes.
            self.rest_tried = None;
            return;
        }
        let result = match copy.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Disconnected) => Err("The play copy worker stopped".into()),
            Err(mpsc::TryRecvError::Empty) => {
                self.rest_copy = Some(copy);
                return;
            }
        };
        if !copy.matches(app) {
            // drive_rest asks once for the latest document.
            self.rest_tried = None;
            return;
        }
        self.start_prepared(app, result.map(Some));
    }

    fn start_prepared(&mut self, app: &mut App, copy: Result<Option<Ready>, String>) {
        let result = copy.and_then(|ready| {
            let variant = Self::chosen_variant(app)?;
            let mut launch = self.prepare_with_copy(app, variant.as_deref(), None, ready)?;
            launch.hold = true;
            app.pairing.view.choose(super::camera::Mode::Editor, None);
            self.run_launch(app, launch)
        });
        match result {
            Ok(()) => app.pairing.start_failure = None,
            Err(why) => {
                app.error(format!("Live view: {why}"));
                app.pairing.start_failure = Some(why);
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::app::Action;
    use crate::play::{testing::Temp, tests::move_flag};
    use std::time::Duration;

    #[test]
    fn a_completed_copy_only_replaces_the_override_when_published() {
        let t = Temp::new("warm-publish");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(t.map("example")));
        move_flag(&mut app, [4., 5., 6.]);
        let path = t.0.join("play.map");
        std::fs::write(&path, b"old").unwrap();
        let job = Pending::start(&app, t.0.clone()).unwrap();
        let ready = job.receiver.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert!(job.matches(&app));
        ready.publish(&path).unwrap();
        let expected = t.0.join("expected.map");
        scenario_edit::save::save_preview(
            app.session.source().unwrap(),
            app.session.scenario().unwrap(),
            &expected,
        )
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), std::fs::read(expected).unwrap());
    }

    #[test]
    fn the_worker_cannot_publish_an_older_document() {
        let t = Temp::new("warm-copy");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(t.map("example")));
        let job = Pending::start(&app, t.0.clone()).unwrap();
        app.session.camera_mut().yaw += 0.25;
        assert!(job.matches(&app));
        move_flag(&mut app, [4., 5., 6.]);
        assert!(!job.matches(&app));
        let ready = job.receiver.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        let private = ready.0.clone();
        assert!(private.is_file());
        drop(ready);
        assert!(!private.exists());
    }
}
