//! A start and a reload with the package in front, on the invented map and
//! the invented game. No game, no game data.
use super::*;
use crate::app::play_package::tests::{STORM, has_tag, put_tag};
use crate::app::{Action, package_doc};
use crate::play::NO_WAVE_GROUND;
use crate::play::mode;
use crate::play::testing::Temp;
use crate::play::testing::fake::{own_at_rest, until};
use crate::play::tests::move_flag;

/// The invented map, laid out as a retail one is, open from an invented
/// disc, with the package `mine`, which saves go to and which adds a tag of
/// `source`. The scratch directory has the same map as `example.map`.
fn on_disc(tag: &str, source: &str) -> (Temp, App, Play) {
    on_disc_of(tag, source, &scenario_edit::fixture::fixture_retail())
}

fn on_disc_of(tag: &str, source: &str, bytes: &[u8]) -> (Temp, App, Play) {
    let t = Temp::new(tag);
    let disc = t.0.join("disc");
    std::fs::create_dir_all(disc.join("maps")).unwrap();
    std::fs::write(disc.join("default.xbe"), b"invented").unwrap();
    let map = disc.join("maps/example.map");
    for at in [&map, &t.0.join("example.map")] {
        std::fs::write(at, bytes).unwrap();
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

/// The game would run a plain round there, and say why in its log alone.
#[test]
fn firefight_on_a_level_without_its_ground_is_refused_in_words() {
    let (_t, mut app, mut play) = on_disc("firefight-start", STORM);
    let map = app.session.map_name().unwrap().to_owned();
    app.pairing.modes.set(&map, mode::Mode::Firefight);
    assert_eq!(play.start_own(&mut app).unwrap_err(), NO_WAVE_GROUND);
    app.pairing.modes.set(&map, mode::Mode::Default);
    assert_eq!(Play::chosen_variant(&app), Ok(None));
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

#[test]
fn a_device_gets_the_level_with_its_edits_and_the_package() {
    let (t, mut app, mut play) = on_disc("with-package-device", STORM);
    let dir = t.0.join("device");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("before.map"), b"the level before it").unwrap();
    move_flag(&mut app, [5.0, 6.0, 7.0]);
    let front = Play::front_for(&mut app, &dir, None).unwrap();
    assert_eq!((front.words.as_str(), front.level.as_str()), ("example", "example"));
    assert_eq!((front.variant, front.bots, front.mission), (None, None, None));
    let copy = front.copy.unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("studio-package-map")).unwrap(), "example", "played as it was written");
    assert!(!dir.join("before.map").exists());
    let left = front.left.expect("the package is still to go in");
    assert_eq!(left.words, "Putting Mine into the level");
    assert!(!has_tag(&copy, "storm"));
    (left.does)().unwrap();
    assert!(has_tag(&copy, "storm"));

    // It is the level a start here plays.
    assert!(play.package_first(&mut app, None, &mut None, Then::Keep).unwrap());
    built(&mut play, &mut app);
    assert!(std::fs::read(started(&mut play, &mut app)).unwrap() == std::fs::read(&copy).unwrap());

    app.set_play_with(false).unwrap();
    assert_eq!(Play::front_for(&mut app, &dir, None).unwrap().left, None);
}

fn mission() -> content::campaign_list::LevelInfo {
    content::campaign_list::LevelInfo::parse("map = \"example\"\nname = \"The Way In\"\ndifficulty = \"legendary\"\nskulls = [\"iron\"]\n").unwrap()
}

#[test]
fn a_device_gets_the_bots_of_the_play_menu() {
    use boot::editor_bots::{Difficulty, Request as Bots};
    let (t, mut app, mut play) = on_disc("with-package-device-bots", STORM);
    let dir = t.0.join("device");
    std::fs::create_dir_all(&dir).unwrap();
    play.bots = Some(Bots { count: 5, difficulty: Difficulty::Heroic });
    play.update(&mut app);
    let front = Play::front_for(&mut app, &dir, None).unwrap();
    assert_eq!(front.words, "example, 5 bots");
    let bots = front.bots.unwrap();
    assert_eq!((bots.count, bots.difficulty.as_str()), (5, "heroic"));
    let why = Play::front_for(&mut app, &dir, Some(&mission())).unwrap_err();
    assert!(why.contains("needs a campaign level"), "{why}");
}

#[test]
fn a_device_gets_a_campaign_level_as_its_mission_and_no_bots() {
    use boot::editor_bots::{Difficulty, Request as Bots};
    let mut bytes = scenario_edit::fixture::fixture_retail();
    bytes[0x140..0x144].fill(0);
    let (t, mut app, mut play) = on_disc_of("with-package-device-mission", STORM, &bytes);
    let dir = t.0.join("device");
    std::fs::create_dir_all(&dir).unwrap();
    play.bots = Some(Bots { count: 5, difficulty: Difficulty::Heroic });
    play.update(&mut app);
    let front = Play::front_for(&mut app, &dir, Some(&mission())).unwrap();
    assert_eq!(front.words, "The Way In, as a mission");
    assert_eq!((front.variant, front.bots), (None, None));
    let sent = content::campaign_list::LevelInfo::parse(&front.mission.unwrap()).unwrap();
    assert_eq!(sent, mission());
    let alone = Play::front_for(&mut app, &dir, None).unwrap();
    assert_eq!((alone.words.as_str(), alone.bots, alone.mission), ("example", None, None));
}
