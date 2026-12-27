//! A start and a reload with the package in front, on the invented map and
//! the invented game. No game, no game data.
use super::*;
use crate::app::play_package::tests::{STORM, has_tag, put_tag};
use crate::app::{Action, package_doc};
use crate::play::testing::Temp;
use crate::play::testing::fake::{own_at_rest, until};
use crate::play::tests::move_flag;

/// The invented map, laid out as a retail one is, open from an invented
/// disc, with the package `mine`, which saves go to and which adds a tag of
/// `source`. The scratch directory has the same map as `example.map`.
fn on_disc(tag: &str, source: &str) -> (Temp, App, Play) {
    let t = Temp::new(tag);
    let disc = t.0.join("disc");
    std::fs::create_dir_all(disc.join("maps")).unwrap();
    std::fs::write(disc.join("default.xbe"), b"invented").unwrap();
    let map = disc.join("maps/example.map");
    for at in [&map, &t.0.join("example.map")] {
        std::fs::write(at, scenario_edit::fixture::fixture_retail()).unwrap();
    }
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.edits_to_target();
    let data = app.data_root();
    package_doc::new(&data, "mine", "Mine").unwrap();
    package_doc::edit_target(&data, Some("mine"), false).unwrap();
    app.packages_changed();
    app.dispatch(Action::OpenSource(map));
    put_tag(&app, "mine", "storm", source);
    let mut play = Play::new();
    play.h2_path = "/opt/h2".into();
    (t, app, play)
}

/// Poll until the build under way has finished.
fn built(play: &mut Play, app: &mut App) {
    let end = Instant::now() + Duration::from_secs(25);
    while play.builds_package() {
        assert!(Instant::now() < end, "the package's build did not finish in 25 s");
        play.poll_package(app);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The map file a start made now would play.
fn started(play: &mut Play, app: &mut App) -> PathBuf {
    let launch = play.prepare(app).unwrap();
    launch::launch_copy(launch.map_dir.as_deref().unwrap(), &launch.level)
}

#[test]
fn a_start_waits_for_the_package_once() {
    let (_t, mut app, mut play) = on_disc("with-package", STORM);
    let ask = || Then::Ask(Request::StartOwn);
    assert!(play.package_first(&mut app, None, &mut None, ask()).unwrap(), "it is to be built");
    let build = play.package_build().unwrap();
    assert!(build.asked && build.line().starts_with("Building Mine into example, "), "{}", build.line());
    built(&mut play, &mut app);
    assert_eq!(app.pairing.requests, [Request::StartOwn], "what waited for it goes on");
    assert!(!play.package_first(&mut app, None, &mut None, ask()).unwrap(), "nothing changed: it starts at once");
    let map = started(&mut play, &mut app);
    assert!(has_tag(&map, "storm"));
    assert_eq!(play.packed.next, app.play_with().map(|w| w.key.clone()));

    move_flag(&mut app, [5.0, 6.0, 7.0]);
    assert!(play.package_first(&mut app, None, &mut None, ask()).unwrap(), "another level is another copy");
    assert!(play.drop_asked_build(), "Stop while it is built");
    assert!(!play.builds_package());

    app.set_play_with(false).unwrap();
    assert!(!play.package_first(&mut app, None, &mut None, ask()).unwrap());
    let map = started(&mut play, &mut app);
    assert!(!has_tag(&map, "storm"));
    assert_eq!(play.packed.next, None);
}

#[test]
fn a_package_that_does_not_build_says_so_and_the_way_out() {
    let (_t, mut app, mut play) = on_disc("with-package-bad", "fields:\n  no_such_field: 1\n");
    assert!(play.package_first(&mut app, None, &mut None, Then::Ask(Request::StartOwn)).unwrap());
    built(&mut play, &mut app);
    let why = app.pairing.start_failure.clone().expect("the start says why");
    assert!(why.starts_with("Mine can't be built into example: ") && why.ends_with(WITHOUT), "{why}");
    assert!(why.contains("no_such_field"), "{why}");
    assert!(app.pairing.requests.is_empty(), "the start does not go on without it");
    // The live view is worth having without it.
    assert!(!play.package_first(&mut app, None, &mut None, Then::Rest).unwrap());
    // Asking again tries again.
    assert!(play.package_first(&mut app, None, &mut None, Then::Ask(Request::StartOwn)).unwrap());
}

#[test]
fn a_game_at_rest_loads_the_package_and_play_waits_for_it() {
    let (t, mut app, mut play) = on_disc("with-package-rest", STORM);
    let game = own_at_rest(&mut play, &mut app, "with-package-rest");
    let reloads = || game.calls(MAP_RELOAD);
    assert!(reloads().is_empty(), "nothing is known of what the game was started with");
    play.own_copy = Some(t.0.join("example.map"));
    until(&mut play, &mut app, "the level with the package", |p, a| !reloads().is_empty() && !p.package_due(a));
    let file = reloads()[0]["file"].as_str().unwrap().to_owned();
    assert!(has_tag(Path::new(&file), "storm"));

    put_tag(&app, "mine", "rain", STORM);
    play.request(Request::Play);
    play.update(&mut app);
    assert!(app.pairing.play_due.is_some(), "Play waits for the changed package");
    until(&mut play, &mut app, "Play after the reload", |_, a| reloads().len() == 2 && a.pairing.play_due.is_none());
    assert!(!play.package_due(&app));
    let calls = reloads();
    assert_eq!(calls.len(), 2, "one reload for each change");
    assert!(has_tag(Path::new(calls[1]["file"].as_str().unwrap()), "rain"));
}
