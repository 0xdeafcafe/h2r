//! Opening levels on the worker without a window: a read landing, a
//! superseded one dropped, a failed one, an agent call answered again
//! once its open ended, and the tag document read beside the level
//! (`app::loading`).
use std::path::PathBuf;

use scenario_edit::fixture;
use scenario_edit::layers::LayerId;

use super::*;
use crate::app::tag_doc::Access;
use crate::app::{Action, App, ToolKind};
use editor_core::Status;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2-loading-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
    fn map(&self, name: &str) -> PathBuf {
        let p = self.0.join(format!("{name}.map"));
        std::fs::write(&p, fixture::fixture()).unwrap();
        p
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An app over a folder of `alpha` and `beta`, opening in the background.
fn folder_app(t: &Temp) -> App {
    t.map("alpha");
    t.map("beta");
    folder_app_with(t, &["alpha", "beta"])
}

/// An app over the folder, which lists `maps`, opening in the background.
fn folder_app_with(t: &Temp, maps: &[&str]) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.loads.background = true;
    app.dispatch(Action::OpenSource(t.0.clone()));
    app.wait_loads();
    assert_eq!(app.maps(), maps);
    app
}

fn logged(app: &App) -> Vec<String> {
    app.log().iter().map(|l| l.status.text().to_owned()).collect()
}

#[test]
fn the_shape_lands_first_and_a_new_level_cancels_the_details() {
    let t = Temp::new("details");
    let mut app = folder_app(&t);
    app.loads.background = false;
    app.loads.stream_details = true;
    app.dispatch(Action::SelectMap("alpha".into()));
    assert_eq!(app.loaded_map(), Some("alpha"));
    assert!(!app.loads.busy());
    assert!(app.session.collision().is_none() && app.session.scene().is_none());
    let cancelled = app.loads.details.as_ref().unwrap().cancel.clone();

    app.dispatch(Action::SelectMap("beta".into()));
    assert!(cancelled.load(Ordering::Relaxed));
    assert_eq!(app.loaded_map(), Some("beta"));
    assert!(app.session.collision().is_none());
    let rev = app.session.world_rev();
    app.session.camera_mut().target[1] += 3.;
    let view = *app.session.camera();
    app.wait_loads();
    assert!(app.session.collision().is_some() && app.session.scene().is_some());
    assert_eq!(app.session.world_rev(), rev);
    assert_eq!(*app.session.camera(), view);
    assert!(!app.is_dirty());
}

#[test]
fn a_level_read_on_the_worker_lands_between_frames() {
    let t = Temp::new("lands");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    // The action returns at once: the level is on its way, not in.
    assert!(app.loads.busy());
    assert_eq!(app.loaded_map(), None);
    assert!(!app.session.is_open());
    assert_eq!(app.tool, ToolKind::Scenario);
    assert_eq!(app.loads.opening_target(), Some(("alpha".into(), false)));
    let mut p = app.loading().expect("an open in flight");
    p.elapsed = std::time::Duration::from_millis(749);
    assert!(!p.show_notice());
    p.elapsed = std::time::Duration::from_millis(750);
    assert!(p.show_notice());
    assert_eq!(p.label, "alpha");
    assert!(p.step <= p.of);
    assert!(p.step_text().starts_with("Opening alpha"), "{}", p.step_text());

    app.wait_loads();
    assert!(!app.loads.busy());
    assert!(app.loading().is_none());
    assert_eq!(app.loaded_map(), Some("alpha"));
    assert!(app.session.is_open() && !app.is_dirty());
    assert!(matches!(app.status(), Some(Status::Info(m)) if m.starts_with("opened alpha")));
}

#[test]
fn the_worker_fits_the_opening_picture_once_and_respects_a_camera_move() {
    let t = Temp::new("opening-fit");
    let mut app = folder_app(&t);
    app.frame.picture_aspect = Some(0.75);
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    let opened = *app.session.camera();
    assert!(app.frame.level_framed);
    assert_eq!(app.frame.level_fit, Some((opened, 0.75, false)));
    assert_eq!(opened, scenario_edit::geometry::Camera::frame_play(&app.session.opening_bounds(), 0.75));
    app.sync_bench();
    assert_eq!(*app.session.camera(), opened);

    app.frame.picture_aspect = Some(1.8);
    app.sync_bench();
    assert_eq!(app.frame.level_fit, Some((*app.session.camera(), 1.8, false)));
    app.session.camera_mut().target[0] += 5.0;
    let moved = *app.session.camera();
    app.frame.picture_aspect = Some(1.0);
    app.sync_bench();
    assert_eq!(*app.session.camera(), moved);
}

#[test]
fn a_newer_open_supersedes_one_in_flight_and_its_result_is_dropped() {
    let t = Temp::new("supersede");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    let first = app.loads.generation();
    app.dispatch(Action::SelectMap("beta".into()));
    assert!(app.loads.generation() > first);
    assert_eq!(app.loading().map(|p| p.label), Some("beta".into()));
    assert_eq!(app.loads.opening_target(), Some(("beta".into(), false)));

    app.wait_loads();
    assert_eq!(app.loaded_map(), Some("beta"));
    let log = logged(&app);
    assert!(log.iter().any(|l| l.starts_with("opened beta")), "{log:?}");
    assert!(!log.iter().any(|l| l.starts_with("opened alpha")), "alpha's read is dropped unread: {log:?}");
    assert!(matches!(app.loads.ended(&Open::Map { name: "alpha".into() }), Some(Err(_))));
}

#[test]
fn picking_the_level_already_loading_does_not_start_it_again() {
    let t = Temp::new("same");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    let first = app.loads.generation();
    app.dispatch(Action::SelectMap("alpha".into()));
    assert_eq!(app.loads.generation(), first);
    app.wait_loads();
    assert_eq!(app.loaded_map(), Some("alpha"));
}

#[test]
fn cancel_stops_the_open_and_leaves_no_level() {
    let t = Temp::new("cancel");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    app.cancel_load();
    assert!(!app.loads.busy());
    app.wait_loads();
    assert_eq!(app.loaded_map(), None);
    assert!(matches!(app.status(), Some(Status::Info(m)) if m == "stopped opening alpha"));
}

#[test]
fn a_loose_map_opens_on_the_worker_from_its_source() {
    let t = Temp::new("loose");
    let p = t.map("example");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.loads.background = true;
    app.dispatch(Action::OpenSource(p));
    app.wait_loads();
    assert_eq!(app.loaded_map(), Some("example"));
    assert!(app.session.is_open());
}

#[test]
fn cancelling_a_source_read_keeps_the_open_source_and_level() {
    let first = Temp::new("source-kept");
    let next = Temp::new("source-cancelled");
    next.map("gamma");
    let mut app = folder_app(&first);
    app.loads.background = false;
    app.loads.stream_details = true;
    app.dispatch(Action::SelectMap("alpha".into()));
    assert!(app.loads.details.is_some());
    app.loads.background = true;

    app.dispatch(Action::OpenSource(next.0.clone()));
    assert_eq!(app.source().map(|source| source.path()), Some(first.0.as_path()));
    assert_eq!(app.loaded_map(), Some("alpha"));
    let task = app.activity().into_iter().find(|task| task.key == "source-open").unwrap();
    assert!(task.cancel.is_some());
    app.cancel_work(&task);
    app.wait_loads();
    assert!(app.opening_source().is_none());
    assert!(app.session.collision().is_some() && app.session.scene().is_some());
    assert_eq!(app.source().map(|source| source.path()), Some(first.0.as_path()));
    assert_eq!(app.loaded_map(), Some("alpha"));
    assert!(matches!(app.take_source_outcome(), Some(Err(why)) if why.contains("cancelled")));
}

fn yard_brushes() -> blockout_build::Document {
    starter_map::Template::named("courtyard").unwrap().structure.unwrap()
}

/// Building, Light and the rest hold things of the level they were taken in,
/// and block-out follows one map's brushes.
#[test]
fn another_level_has_no_tool_of_the_last_ones_nor_its_block_out() {
    use crate::app::world_tool::WorldTool;
    for background in [true, false] {
        let t = Temp::new(if background { "tools-worker" } else { "tools-inline" });
        let mut app = folder_app(&t);
        app.loads.background = background;
        for held in [WorldTool::Building, WorldTool::Light, WorldTool::Sky, WorldTool::Squad, WorldTool::Fog] {
            app.dispatch(Action::SelectMap("alpha".into()));
            app.wait_loads();
            app.take_world_tool(held).unwrap();
            app.lighting_tool.selected = Some("placed:0".into());
            app.world.through = true;
            app.blockout.open_in_memory("yard", yard_brushes(), None);
            app.plan.tool.path.push([0.0, 0.0]);
            assert!(app.blockout.on && app.layer_count(LayerId::Blockout) > 0);

            app.dispatch(Action::SelectMap("beta".into()));
            app.wait_loads();
            assert_eq!(app.loaded_map(), Some("beta"));
            assert_eq!(app.world_tool(), WorldTool::Select, "{held:?}");
            assert_eq!(app.lighting_tool.selected, None);
            assert!(!app.world.through);
            assert!(!app.blockout.on && app.blockout.doc().is_none() && app.plan.tool.path.is_empty());
            assert_eq!(app.layer_count(LayerId::Blockout), 0, "the level's tree lists none");
        }
    }
}

#[test]
fn a_level_that_closes_takes_its_tool_along_and_the_same_one_read_again_keeps_it() {
    use crate::app::world_tool::WorldTool;
    let t = Temp::new("tools-again");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    app.take_world_tool(WorldTool::Building).unwrap();
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    assert_eq!(app.world_tool(), WorldTool::Building);

    app.dispatch(Action::CloseDoc(crate::app::Doc::Map));
    assert!(!app.session.is_open());
    assert_eq!(app.world_tool(), WorldTool::Select);
}

#[test]
fn a_failed_source_read_reports_why_and_keeps_the_open_source() {
    let first = Temp::new("source-before-failure");
    let next = Temp::new("source-failed");
    let mut app = folder_app(&first);
    let missing = next.0.join("missing.iso");
    app.dispatch(Action::OpenSource(missing.clone()));
    assert!(app.opening_source().is_some());
    app.wait_loads();

    assert_eq!(app.source().map(|source| source.path()), Some(first.0.as_path()));
    assert!(matches!(app.take_source_outcome(), Some(Err(why)) if why.contains("missing.iso")));
    let generation = app.loads.generation();
    assert!(app.replay_loads(|app| app.perform(Action::OpenSource(missing), true)).is_err());
    assert_eq!(app.loads.generation(), generation);
}

#[test]
fn a_replayed_source_open_keeps_its_superseded_outcome_after_another_lands() {
    let first = Temp::new("source-superseded");
    let second = Temp::new("source-superseding");
    first.map("alpha");
    second.map("beta");
    let mut app = App::new();
    app.set_data_root(second.0.join("data"));
    app.loads.background = true;
    app.dispatch(Action::OpenSource(first.0.clone()));
    app.dispatch(Action::OpenSource(second.0.clone()));
    app.wait_loads();

    let generation = app.loads.generation();
    assert!(app.replay_loads(|app| app.perform(Action::OpenSource(first.0.clone()), true)).is_err());
    assert_eq!(app.loads.generation(), generation);
    assert_eq!(app.source().map(|source| source.path()), Some(second.0.as_path()));
}

#[test]
fn a_source_lands_before_the_requested_level_and_replays_without_reading_again() {
    let t = Temp::new("source-then-level");
    t.map("gamma");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.loads.background = true;
    app.dispatch(Action::OpenSource(t.0.clone()));
    assert!(app.source().is_none());
    assert!(app.opening_source().is_some());
    app.dispatch(Action::SelectMap("gamma".into()));
    app.wait_loads();

    assert_eq!(app.maps(), &["gamma"]);
    assert_eq!(app.loaded_map(), Some("gamma"));
    let generation = app.loads.generation();
    let replayed = app.replay_loads(|app| app.perform(Action::OpenSource(t.0.clone()), true));
    assert!(replayed.is_ok(), "{replayed:?}");
    assert_eq!(app.loads.generation(), generation);
    assert_eq!(app.loaded_map(), Some("gamma"));
}

#[test]
fn a_failed_read_is_an_error_and_a_replayed_call_fails_the_same_without_reading_again() {
    let t = Temp::new("fails");
    t.map("alpha");
    t.map("beta");
    std::fs::write(t.0.join("broken.map"), b"not a cache file").unwrap();
    let mut app = folder_app_with(&t, &["alpha", "beta", "broken"]);
    app.dispatch(Action::SelectMap("broken".into()));
    assert!(app.loads.busy(), "the read starts on the worker");
    app.wait_loads();
    assert_eq!(app.loaded_map(), None);
    let log = logged(&app);
    assert!(log.iter().any(|l| l.starts_with("broken: ")), "{log:?}");

    // The agent call that started it, answered again once it ended.
    let generation = app.loads.generation();
    let r = app.replay_loads(|app| app.perform(Action::SelectMap("broken".into()), true));
    assert!(r.is_err(), "{r:?}");
    assert_eq!(app.loads.generation(), generation, "the replay does not read again");
    assert!(!app.loads.busy());
}

#[test]
fn a_replayed_call_finds_its_landed_level_open() {
    let t = Temp::new("replay");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    let generation = app.loads.generation();
    let r = app.replay_loads(|app| app.perform(Action::SelectMap("alpha".into()), true));
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(app.loads.generation(), generation);
    assert_eq!(app.loaded_map(), Some("alpha"));
}

#[test]
fn a_tag_of_another_level_opens_once_that_level_lands() {
    let t = Temp::new("then");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    // The invented map's scenario tag (its header leaves the scenario
    // path empty, so `source_identity` has none to give).
    app.dispatch(Action::OpenAsset {
        asset: "tag:scnr:levels/test/fixture".into(),
        map: Some("beta".into()),
    });
    assert!(app.loads.busy(), "beta loads first");
    app.wait_loads();
    assert_eq!(app.loaded_map(), Some("beta"));
    assert!(app.loads.then.is_none(), "the action ran again once beta landed");
}

/// A map's tag rows, for comparing two documents.
fn tag_rows(doc: &TagDoc) -> Vec<(map::TagId, String, u32, u32, Access, Option<String>)> {
    doc.tags()
        .iter()
        .map(|t| (t.id, t.name.clone(), t.address, t.size, t.access.clone(), t.elsewhere.clone()))
        .collect()
}

#[test]
fn the_worker_reads_the_tag_document_beside_the_level() {
    let t = Temp::new("tags-ahead");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    assert!(app.tags.is_open(), "the landing took the worker's tag document");
    assert_eq!(app.tags.for_rev, Some(app.session.world_rev()));
    let rev = app.tags.rev();
    app.sync_tags();
    assert_eq!(app.tags.rev(), rev, "the UI thread reads nothing again");

    // The document `App::sync_tags` would have read.
    let mut map = app.session.source().unwrap().open().unwrap();
    let mut inline = TagDoc::new(app.tags.registry());
    inline.load(&mut map).unwrap();
    crate::app::tag_browse::resolve_elsewhere(app.source().unwrap(), &mut inline, "alpha");
    assert!(!tag_rows(&inline).is_empty());
    assert_eq!(tag_rows(&app.tags), tag_rows(&inline));
}

#[test]
fn a_tag_read_for_another_level_is_left_to_sync_tags() {
    let t = Temp::new("tags-other");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    let plan = TagsPlan {
        registry: app.tags.registry(),
        shared: app.source().map(SharedCacheFiles::of),
        library: app.source().map(|s| s.path().to_path_buf()),
    };
    let go = AtomicBool::new(false);
    let alpha = app.session.source().cloned().unwrap();
    let beta = EditSource::region(t.0.join("beta.map"), None);
    app.tags.close();
    app.tags.for_rev = None;

    // Another source, or the open source under another name: dropped.
    app.adopt_tags(plan.read(&beta, "alpha", &go).expect("beta's tags read"));
    assert!(!app.tags.is_open());
    app.adopt_tags(plan.read(&alpha, "beta", &go).expect("alpha's tags read"));
    assert!(!app.tags.is_open());
    // Another library: dropped.
    let elsewhere = TagsPlan { library: Some(t.0.join("other")), ..plan };
    app.adopt_tags(elsewhere.read(&alpha, "alpha", &go).unwrap());
    assert!(!app.tags.is_open());
    // The open level's own: taken.
    let plan = TagsPlan { library: app.source().map(|s| s.path().to_path_buf()), ..elsewhere };
    app.adopt_tags(plan.read(&alpha, "alpha", &go).unwrap());
    assert!(app.tags.is_open());
    assert_eq!(app.tags.for_rev, Some(app.session.world_rev()));
    // A stopped open reads no tags.
    assert!(plan.read(&alpha, "alpha", &AtomicBool::new(true)).is_none());
}

#[test]
fn a_stopped_open_lands_no_tag_document() {
    let t = Temp::new("tags-cancel");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    app.cancel_load();
    app.wait_loads();
    assert!(!app.tags.is_open());
}

#[test]
fn shared_caches_open_on_the_worker_as_the_source_opens_them() {
    let t = Temp::new("tags-shared");
    t.map("alpha");
    t.map("shared");
    let source = editor_core::MapSource::open(&t.0).unwrap();
    let files = SharedCacheFiles::of(&source);
    let worker = files.open("shared").expect("shared.map opens");
    let inline = source.open_map("shared").unwrap();
    assert_eq!(worker.tags().len(), inline.tags().len());
    assert_eq!(worker.header().name, inline.header().name);
    // A cache the source lacks is left out, as `open_map` fails it.
    assert!(source.open_map("mainmenu").is_err());
    assert!(files.open("mainmenu").is_none());
}

/// The play copy ("The play copy" in docs/apps/studio/loading.md): a
/// background open of a level the World rests on starts it beside the
/// read; an inline, superseded, stopped or unwanted open keeps none.
#[test]
fn a_background_open_starts_the_play_copy_only_when_the_world_rests_on_it() {
    let t = Temp::new("play-copy");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    assert!(!app.loads.has_play_copy(), "live_world off: no copy");

    app.pairing.live_world = true;
    app.dispatch(Action::SelectMap("beta".into()));
    app.wait_loads();
    assert!(app.loads.has_play_copy(), "the landing keeps the open's copy");
    let copy = app.loads.take_play_copy().expect("of the open that landed");
    drop(copy);

    // A newer open supersedes the read and drops the last one's copy.
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    assert!(app.loads.has_play_copy());
    app.dispatch(Action::SelectMap("beta".into()));
    assert!(!app.loads.has_play_copy(), "another open drops it");
    assert!(app.loads.take_play_copy().is_none(), "nor is one handed over mid-read");
    app.cancel_load();
    app.wait_loads();
    assert!(!app.loads.has_play_copy(), "a stopped open keeps none");

    // Inline opens read once and keep none.
    app.loads.background = false;
    app.dispatch(Action::SelectMap("beta".into()));
    assert_eq!(app.loaded_map(), Some("beta"));
    assert!(!app.loads.has_play_copy());
}
