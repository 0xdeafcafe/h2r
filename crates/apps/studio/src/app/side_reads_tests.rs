//! The reads beside a level's on the worker, without a window: what waits,
//! what lands, and which of two asks is acted on (`app::side_reads`).
use std::path::PathBuf;

use geometry_edit::TargetKind;
use scenario_edit::fixture;

use super::*;
use crate::app::disc::DiscAction;
use crate::app::modeling::ModelAction;
use crate::app::textures::BitmapAction;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2-side-reads-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An app on level `alpha` (textured) of a folder that also has `beta`,
/// `gamma` and `shared`, reading in the background.
fn app(t: &Temp) -> App {
    std::fs::write(t.0.join("alpha.map"), fixture::fixture_with_textured_bsp()).unwrap();
    for name in ["beta", "gamma", "shared"] {
        std::fs::write(t.0.join(format!("{name}.map")), fixture::fixture()).unwrap();
    }
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.loads.background = true;
    app.dispatch(Action::OpenSource(t.0.clone()));
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    assert_eq!(app.loaded_map(), Some("alpha"));
    app
}

fn browse(app: &mut App, map: &str) {
    app.dispatch(Action::BrowseTags(Some(map.into())));
}

#[test]
fn another_maps_tags_are_read_on_the_worker_and_shown_once_in() {
    let t = Temp::new("browse");
    let mut app = app(&t);
    browse(&mut app, "beta");
    // The action returns at once and the open map's tags stay on show.
    assert!(app.reads.busy());
    assert_eq!(app.browsing(), None);
    assert_eq!(app.reads.running(), None, "a short read never flashes in the footer");
    app.reads.pending[0].started -= SHOWS;
    assert_eq!(app.reads.running(), Some("Reading beta's tags"));
    assert!(app.activity().iter().any(|task| task.name == "Reading beta's tags"));

    app.wait_loads();
    assert_eq!(app.browsing(), Some("beta"));
    assert!(!app.shown_tags().tags().is_empty());
    assert!(app.reads.ready.is_empty(), "the read is taken, not kept");
    // The same tags an inline read has.
    let read = app.shown_tags().tags().len();
    app.dispatch(Action::BrowseTags(None));
    app.loads.background = false;
    browse(&mut app, "beta");
    assert_eq!(app.shown_tags().tags().len(), read);
}

#[test]
fn the_newest_map_asked_for_is_the_one_shown() {
    let t = Temp::new("newest");
    let mut app = app(&t);
    browse(&mut app, "beta");
    browse(&mut app, "gamma");
    app.wait_loads();
    assert_eq!(app.browsing(), Some("gamma"));
    assert!(app.reads.ready.is_empty(), "beta's read is dropped");

    // Going back to the open map drops the read still running.
    browse(&mut app, "beta");
    app.dispatch(Action::BrowseTags(None));
    app.wait_loads();
    assert_eq!(app.browsing(), None);

    // So does opening a level.
    browse(&mut app, "beta");
    app.dispatch(Action::SelectMap("gamma".into()));
    app.wait_loads();
    assert_eq!((app.loaded_map(), app.browsing()), (Some("gamma"), None));
}

/// Fire of a rifle whose level is only looked at opens that level first.
#[test]
fn a_tag_that_is_only_looked_at_is_tried_once_its_level_is_open() {
    use crate::play::try_it::{self, Kind};
    let t = Temp::new("try-looked-at");
    let mut app = app(&t);
    browse(&mut app, "beta");
    app.wait_loads();
    assert_eq!(try_it::level_to_open(&app), Some("beta"));
    let tag = map::TagId(0);
    assert_eq!(try_it::off(&app, Kind::Fire, tag).as_deref(), Some("Open beta first: its tags are only looked at"));
    app.dispatch(Action::TryTag { kind: Kind::Fire, asset: r"tag:weap:objects\none".into(), map: "beta".into() });
    app.wait_loads();
    assert_eq!((app.loaded_map(), app.browsing()), (Some("beta"), None));
    assert_eq!(try_it::level_to_open(&app), None);
    assert!(app.pairing.requests.is_empty(), "the level has no such tag, so nothing starts");

    // A shared cache is no level: there is nothing to open.
    browse(&mut app, "shared");
    app.wait_loads();
    assert_eq!(try_it::level_to_open(&app), None);
    assert!(try_it::launch_off(&app, Kind::Fire, tag).unwrap().contains("no level to play"));
}

#[test]
fn a_shared_cache_picked_as_a_level_turns_to_the_tags_tool_once_read() {
    let t = Temp::new("shared");
    let mut app = app(&t);
    app.dispatch(Action::SelectMap("shared".into()));
    assert!(app.reads.busy() && !app.loads.busy());
    app.wait_loads();
    assert_eq!((app.browsing(), app.tool), (Some("shared"), ToolKind::Tags));
    assert_eq!(app.loaded_map(), Some("alpha"), "the level stays open");
}

#[test]
fn a_map_that_does_not_read_says_so_once_and_is_not_read_for_ever() {
    let t = Temp::new("bad");
    let mut app = app(&t);
    std::fs::write(t.0.join("beta.map"), b"not a map").unwrap();
    browse(&mut app, "beta");
    app.wait_loads();
    assert_eq!(app.browsing(), None);
    assert!(!app.reads.busy());
    let said = app.log().iter().filter(|l| l.status.text().starts_with("tags: beta:")).count();
    assert_eq!(said, 1);
}

#[test]
fn a_tag_of_another_map_opens_once_that_map_is_read() {
    let t = Temp::new("disc");
    let mut app = app(&t);
    let tag = app.tags.tags()[0].id;
    app.dispatch(Action::Disc(DiscAction::Open { map: "beta".into(), tag, field: None }));
    assert_eq!(app.browsing(), None);
    app.wait_loads();
    assert_eq!(app.browsing(), Some("beta"));
    assert_eq!(app.shown_tags().selected, Some(tag));
    assert_eq!(app.disc.error, None);
}

#[test]
fn a_bitmap_is_decoded_on_the_worker_and_the_last_one_picked_is_shown() {
    let t = Temp::new("bitmap");
    let mut app = app(&t);
    let (tag, _) = app.texture_tags()[0].clone();
    app.dispatch(Action::Bitmap(BitmapAction::Select { tag, image: 0 }));
    assert!(app.reads.busy());
    assert_eq!(app.textures.selected, None);
    app.wait_loads();
    assert_eq!(app.textures.selected, Some(tag));
    assert!(!app.textures.open[&tag].images.is_empty());
    // Open now: picking it again reads nothing.
    app.dispatch(Action::Bitmap(BitmapAction::Select { tag, image: 0 }));
    assert!(!app.reads.busy());
}

#[test]
fn a_mesh_opens_once_read_and_not_at_all_when_left_meanwhile() {
    let t = Temp::new("mesh");
    let mut app = app(&t);
    let cluster = Target::new(TargetKind::Cluster, fixture::id(4), 0);
    app.dispatch(Action::Model(ModelAction::Open(cluster)));
    assert!(app.reads.busy() && !app.modeling.session.is_open(cluster));
    app.dispatch(Action::Model(ModelAction::Close(cluster)));
    app.wait_loads();
    assert!(!app.modeling.session.is_open(cluster), "left before it was in");

    app.dispatch(Action::Model(ModelAction::Open(cluster)));
    app.wait_loads();
    assert_eq!(app.modeling.session.active, Some(cluster));
    assert_eq!(app.modeling.session.mesh(cluster).unwrap().face_count(), 2);
}

#[test]
fn a_call_reads_inline_and_one_held_asks_again_itself() {
    let t = Temp::new("call");
    let mut app = app(&t);
    app.reads_for_call(false, |app| browse(app, "beta"));
    assert_eq!(app.browsing(), Some("beta"), "its answer has the read in");

    app.reads.socket = true;
    let asked = app.reads.asked();
    app.reads_for_call(true, |app| browse(app, "gamma"));
    app.reads.socket = false;
    assert!(app.reads.busy() && app.reads.asked() > asked);
    app.wait_loads();
    assert_eq!(app.browsing(), Some("beta"), "nothing follows until the call runs again");
    app.replay_loads(|app| browse(app, "gamma"));
    assert_eq!(app.browsing(), Some("gamma"));
    assert!(app.reads.ready.is_empty());
}
