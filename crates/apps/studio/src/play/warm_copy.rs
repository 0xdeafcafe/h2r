//! Prepare the automatic World launch without blocking Studio on map I/O.
//! The worker only owns a private file. A manual launch, an attachment or a
//! different document can supersede it without touching the live override.
//! A background open starts the same copy beside its read (`Pending::offered`,
//! docs/apps/studio/loading.md, "The play copy"); Play takes it on its first
//! automatic start when it still fits.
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
    if source.bytes.is_some() || source.is_store() {
        return None;
    }
    let meta = source.path.metadata().ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

pub(crate) struct Pending {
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
        let source = app.session.source().ok_or("no map source")?.clone();
        let snapshot = PreviewSnapshot::new(app.session.scenario().ok_or("open a scenario first")?);
        Self::spawn(source, snapshot, app.session.world_rev(), root)
    }

    /// Whether an open of `map` is worth an early copy: the World rests
    /// on Studio's own game in the native sandbox, and nothing plays.
    /// Play checks everything again when it takes the copy.
    pub(crate) fn wanted(app: &App, map: &str) -> bool {
        app.pairing.live_world
            && app.pairing.play_state == PlayState::Idle
            && app.pairing.modes.setups.get(map).map_or(setup::Sandbox::Native, |s| s.sandbox)
                == setup::Sandbox::Native
    }

    /// The copy a background open starts once its scenario reads
    /// (`read_map_offering`). A store image launches without one. Its
    /// world revision is the landing's ([`Pending::landed`]).
    pub(crate) fn offered(source: &MapSource, snapshot: PreviewSnapshot) -> Option<Self> {
        if source.is_store() {
            return None;
        }
        Self::spawn(source.clone(), snapshot, u64::MAX, launch::scratch()).ok()
    }

    /// The open landed: the copy is of the session's new revision.
    pub(crate) fn landed(&mut self, world: u64) {
        self.world = world;
    }

    fn spawn(source: MapSource, snapshot: PreviewSnapshot, world: u64, root: PathBuf) -> Result<Self, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let snapshot = Arc::new(snapshot);
        let (send, receiver) = mpsc::sync_channel(1);
        let pending = Self {
            world,
            stamp: stamp(&source),
            source: source.clone(),
            snapshot: snapshot.clone(),
            receiver,
        };
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        std::thread::Builder::new()
            .name("Studio play copy".into())
            .spawn(move || {
                let out = Ready(root.join(format!("preparing-{serial}.map")));
                let result = std::fs::create_dir_all(&root)
                    .map_err(|e| e.to_string())
                    .and_then(|()| snapshot.write(&source, &out.0).map_err(|e| e.to_string()))
                    .map(|_| out);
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
                    && source.store_hash() == self.source.store_hash()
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
    /// Only an unchanged native image has the exact layout Studio read.
    /// Variants may install extra tags, and saved edits still differ from
    /// the source even after the dirty flag clears.
    pub(super) fn store_preview(app: &App) -> Option<workspace::serve::StorePreview> {
        let session = &app.session;
        let source = session.source()?;
        let stem = source.store_name()?;
        if !stem.eq_ignore_ascii_case(session.map_name()?)
            || session.package_dir().is_some()
            || session.scenario()?.changes() != scenario_edit::Changes::default()
            || app.textures.is_unsaved(false)
            || app.has_sky_takes(&super::look::bare(stem))
        {
            return None;
        }
        Some(workspace::serve::StorePreview {
            stem: stem.to_owned(),
            hash: source.store_hash()?.to_owned(),
            imported: session.is_derived(),
        })
    }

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
        // Taken whatever happens: one left behind is dropped, its file
        // with it.
        let early = app.loads.take_play_copy();
        if !self.needs_rest_copy(app) || self.rest_copy.is_some() {
            return;
        }
        let setup = setup::current(app);
        if setup.sandbox != setup::Sandbox::Native
            || (setup.loadout == Default::default()
                && Self::store_preview(app).is_some()
                && Self::chosen_variant(app).is_ok_and(|v| v.is_none()))
        {
            self.start_prepared(app, Ok(None));
            return;
        }
        // The copy the open started, when it is still of this document.
        if let Some(copy) = early.filter(|c| c.matches(app)) {
            self.rest_copy = Some(copy);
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
            // The held game's first frame is drawn before any `render.view`.
            let aspect = launch
                .size
                .filter(|[w, h]| *w > 0 && *h > 0)
                .map_or(super::camera::DEFAULT_ASPECT, |[w, h]| w as f32 / h as f32);
            launch.editor_view = super::camera::Pose::of(app.session.camera(), aspect);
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
    fn only_the_unchanged_store_document_can_launch_directly() {
        use tags::repo::skeleton::{Extents, Skeleton};
        let t = Temp::new("store-play");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        let disc = t.0.join("disc");
        std::fs::create_dir_all(disc.join("maps")).unwrap();
        std::fs::write(disc.join("default.xbe"), b"invented").unwrap();
        let path = disc.join("maps/example.map");
        std::fs::copy(t.map("example"), &path).unwrap();
        app.dispatch(Action::OpenSource(path.clone()));
        let bytes = std::fs::read(&path).unwrap();
        let len = bytes.len() as u64;
        let file = tags::repo::StoreFile::from_parts(
            "example",
            Skeleton { len, ranges: vec![(0, len)], bytes },
            Extents { file: "aa".repeat(32), len, extents: vec![] },
            t.0.join("raw"),
        ).unwrap();
        app.session.open(MapSource::file(path).with_store(file)).unwrap();
        let preview = Play::store_preview(&app).unwrap();
        assert_eq!(preview.stem, "example");
        assert_eq!(preview.hash, "aa".repeat(32));
        assert!(!preview.imported);
        let mut play = Play::new();
        play.h2_path = "/opt/h2".into();
        let launch = play.prepare(&mut app).unwrap();
        assert_eq!(launch.level, "example");
        let dir = launch.map_dir.unwrap();
        assert_eq!(workspace::serve::StorePreview::read(&dir).unwrap(), Some(preview));
        assert!(!dir.join("example.map").exists());
        std::fs::remove_dir_all(dir).unwrap();
        move_flag(&mut app, [4., 5., 6.]);
        assert!(Play::store_preview(&app).is_none());
        app.session.save_as(t.0.join("saved.map")).unwrap();
        assert!(!app.session.is_dirty());
        assert!(Play::store_preview(&app).is_none());
    }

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

    /// The World rests on `example`, opened on the worker over a folder.
    fn opened_in_background(t: &Temp) -> App {
        t.map("example");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.pairing.live_world = true;
        app.loads.background = true;
        app.dispatch(Action::OpenSource(t.0.clone()));
        app.dispatch(Action::SelectMap("example".into()));
        app.wait_loads();
        assert_eq!(app.loaded_map(), Some("example"));
        app
    }

    fn resting() -> Play {
        let mut play = Play::new();
        play.rest_tried = Some("example".into());
        play
    }

    #[test]
    fn the_copy_started_beside_the_read_is_the_documents_preview() {
        let t = Temp::new("early-copy");
        let mut app = opened_in_background(&t);
        let copy = app.loads.take_play_copy().expect("the open started the copy");
        assert!(copy.matches(&app), "same source, revision, stamp and snapshot");
        let ready = copy.receiver.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        let expected = t.0.join("expected.map");
        scenario_edit::save::save_preview(
            app.session.source().unwrap(),
            app.session.scenario().unwrap(),
            &expected,
        )
        .unwrap();
        assert_eq!(std::fs::read(&ready.0).unwrap(), std::fs::read(expected).unwrap());
    }

    #[test]
    fn the_first_rest_start_takes_the_open_s_copy() {
        let t = Temp::new("early-handoff");
        let mut app = opened_in_background(&t);
        let mut play = resting();
        assert!(app.loads.has_play_copy());
        play.begin_rest_copy(&mut app);
        assert!(!app.loads.has_play_copy(), "taken, not written again");
        assert!(play.rest_copy.as_ref().is_some_and(|c| c.matches(&app)));
    }

    #[test]
    fn an_edited_document_or_another_sandbox_gets_no_stale_copy() {
        let t = Temp::new("early-stale");
        let mut app = opened_in_background(&t);
        move_flag(&mut app, [4., 5., 6.]);
        let mut play = resting();
        play.begin_rest_copy(&mut app);
        assert!(!app.loads.has_play_copy());
        // A fresh copy of the edited document, never the stale one.
        assert!(play.rest_copy.as_ref().is_some_and(|c| c.matches(&app)));

        // Another sandbox launches its own content: the open starts none.
        let t = Temp::new("early-sandbox");
        let mut app = App::new();
        app.pairing.live_world = true;
        assert!(Pending::wanted(&app, "example"));
        app.pairing.modes.setups.insert(
            "example".into(),
            setup::Setup { sandbox: setup::Sandbox::Halo2, ..Default::default() },
        );
        assert!(!Pending::wanted(&app, "example"));
        app.pairing.live_world = false;
        app.pairing.modes.setups.clear();
        assert!(!Pending::wanted(&app, "example"));

        // Taken by no one: the next open drops it.
        let mut app = opened_in_background(&t);
        app.loads.background = false;
        app.dispatch(Action::SelectMap("example".into()));
        assert!(app.loads.take_play_copy().is_none());
    }
}
