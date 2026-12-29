//! The list of games: what is in it, how each stands, and what is done to
//! one. No disc is read: the maps are invented heads.

use std::time::Duration;

use cmd_import::{Install, Scan};

use super::*;
use crate::app::home_attention::failed_import_fixture;
use crate::app::map_cards::Seen;
use crate::app::map_cards_tests::Temp;

/// A folder at `dir` with a Custom Edition map for each of `stems`.
pub(crate) fn custom_edition(dir: &Path, stems: &[&str]) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    for stem in stems {
        let mut head = vec![0u8; 0x800];
        head[0..4].copy_from_slice(b"daeh");
        head[4..8].copy_from_slice(&h1_map::CE_VERSION.to_le_bytes());
        std::fs::write(dir.join(format!("{stem}.map")), head).unwrap();
    }
    dir.to_owned()
}

pub(crate) fn source(kind: Kind, path: impl Into<PathBuf>, maps: &[&str]) -> Source {
    Source { kind, path: path.into(), maps: maps.iter().map(|m| (*m).to_owned()).collect(), bytes: 42, mtime: 1 }
}

fn app(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app
}

/// Halo 2 as it was converted, Halo Custom Edition and Halo 3 new.
fn three(t: &Temp) -> (App, [String; 3]) {
    let mut app = app(t);
    let sources = vec![
        source(Kind::Halo2Xbox, "/discs/halo2.iso", &["lockout"]),
        source(Kind::Halo1Ce, "/discs/custom", &["timberland"]),
        source(Kind::Halo3Xbox, "/discs/halo3.iso", &["010_jungle"]),
    ];
    let ids = [0, 1, 2].map(|n: usize| source_id(&sources[n]));
    let found = Found::for_test(t.0.join("disc"), Scan { sources, unknown: vec![] }, vec![]);
    app.set_content_for_shot(found.with_state(Kind::Halo2Xbox, Install::UpToDate));
    (app, ids)
}

fn row(app: &mut App, id: &str) -> Row {
    let rows = app.games_rows();
    rows.iter().find(|r| r.id == id).unwrap_or_else(|| panic!("no row {id}: {:?}", rows.iter().map(|r| &r.id).collect::<Vec<_>>())).clone()
}

#[test]
fn each_game_says_how_it_stands_and_what_it_needs_next() {
    let t = Temp::new("games-stand");
    let (mut app, [halo2, custom, halo3]) = three(&t);
    let rows = app.games_rows();
    assert_eq!(app.games_picked(&rows).map(|r| &r.id), Some(&halo2), "the first");
    assert_eq!((row(&mut app, &halo2).says(), row(&mut app, &halo2).next()), ("Ready".to_owned(), Some(Next::Open)));
    for id in [&custom, &halo3] {
        let new = row(&mut app, id);
        assert_eq!((&new.state, new.next(), new.needs()), (&State::New, Some(Next::Convert), false), "it only offers");
        assert!(new.shows(Show::All) && !new.shows(Show::Needs) && !new.shows(Show::Ready));
    }
    // Campaign Evolved is offered until a folder of it was added.
    let evolved = row(&mut app, ADD_EVOLVED);
    assert_eq!((&evolved.state, evolved.next()), (&State::Missing, Some(Next::Add)));
    assert!(row(&mut app, &halo2).fits("lockout") && !row(&mut app, &halo2).fits("sierra"));
}

#[test]
fn two_windows_folders_have_a_name_each() {
    let t = Temp::new("games-windows");
    let mut app = app(&t);
    let sources = vec![
        source(Kind::Halo1Ce, "/discs/h1pc", &["bitmaps", "infinity", "timberland", "ui"]),
        source(Kind::Halo1Ce, "/discs/mine", &["coldsnap"]),
    ];
    let names = |app: &mut App| app.games_rows().iter().filter(|r| r.kind == Some(Kind::Halo1Ce)).map(|r| r.name.clone()).collect::<Vec<_>>();
    app.set_content_for_shot(Found::for_test(t.0.join("disc"), Scan { sources, unknown: vec![] }, vec![]));
    assert_eq!(names(&mut app), ["Halo for Windows", "Halo Custom Edition"]);

    let mut rows = [("/a/one", "Twin"), ("/b/two", "Twin"), ("/c/maps", "Same"), ("/d/maps", "Same"), ("/e", "Lone")]
        .map(|(path, name)| Row::new(path.to_owned(), None, name, Path::new(path), State::Ready));
    tell_apart(&mut rows);
    assert_eq!(rows.map(|r| r.name), ["Twin, one", "Twin, two", "Same, c/maps", "Same, d/maps", "Lone"]);
}

#[test]
fn a_level_that_failed_is_red_until_it_is_left_alone() {
    let t = Temp::new("games-failed");
    let mut app = app(&t);
    failed_import_fixture(&mut app);
    let id = source_id(&app.content().unwrap().scan.sources[0]);
    let bad = row(&mut app, &id);
    assert_eq!((&bad.state, bad.next(), bad.failed().count()), (&State::Failed, Some(Next::Fix), 3));
    assert!(bad.needs() && bad.shows(Show::Needs));
    assert!(bad.failed().all(|l| l.why.is_some()), "each says why");
    let store = bad.store.unwrap();
    app.games_leave_alone(store, "010_jungle", false);
    assert_eq!(row(&mut app, &id).says(), "2 failed");
    app.games_leave_alone(store, "010_jungle", true);
    assert_eq!(row(&mut app, &id).says(), "3 failed", "it is counted again");
    for level in ["010_jungle", "020_base", "030_outskirts"] {
        app.games_leave_alone(store, level, false);
    }
    let alone = row(&mut app, &id);
    assert_eq!((alone.needs(), alone.next()), (false, Some(Next::Convert)));
}

/// The status bar has the game's name and the level it is on, not where
/// the disc is.
#[test]
fn a_conversion_is_said_by_the_name_of_its_game_and_level() {
    let t = Temp::new("games-words");
    let (mut app, [_, _, halo3]) = three(&t);
    app.install_for_test(&halo3, None);
    let words = |app: &App| app.converting_words(&app.content_progress().unwrap());
    assert_eq!(words(&app), ("Converting Halo 3".to_owned(), None));
    app.install_line_for_test("010_jungle: bot nav meshes");
    assert_eq!(words(&app), ("Converting Halo 3: Sierra 117".to_owned(), None));
    assert_eq!(row(&mut app, &halo3).says(), "Converting Sierra 117");
}

#[test]
fn a_second_conversion_waits_and_says_after_what() {
    let t = Temp::new("games-queue");
    let (mut app, [_, custom, halo3]) = three(&t);
    app.install_for_test(&halo3, None);
    assert_eq!(row(&mut app, &halo3).state, State::Converting(None));
    app.games_convert(&custom, What::rest()).unwrap();
    app.games_convert(&custom, What::rest()).unwrap();
    assert_eq!(app.games_json()["waiting"], json!([custom]), "asked for twice it waits once");
    assert_eq!(row(&mut app, &custom).says(), "Next, when Halo 3 is done");
    assert_eq!(row(&mut app, &custom).next(), None);
    assert!(app.games_take_off(&halo3).is_err(), "it can't stop part way");
    app.games_take_off(&custom).unwrap();
    assert_eq!(app.games_json()["waiting"], json!([]), "off the list it is not converted");
}

/// The store of `game` as a conversion under `converter` left it: `opens`
/// are in it, and `failed` could not be converted.
pub(crate) fn stored(app: &mut App, game: StoreGame, converter: &str, opens: &[&str], failed: &[&str]) {
    let dir = ::content::store::tags_root(&app.data_root()).join(game.dir());
    std::fs::create_dir_all(dir.join("levels")).unwrap();
    std::fs::write(dir.join("converter"), converter).unwrap();
    let source = |stem: &&str| format!("disc\tab\t{stem}.map\t{stem}\n");
    std::fs::write(dir.join("sources.txt"), opens.iter().map(source).collect::<String>()).unwrap();
    for stem in opens {
        let entry = format!("stem = \"{stem}\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"{0}\"\nscenario = \"scnr:{0}\\\\levels\\\\{stem}\"\n", game.dir());
        std::fs::write(dir.join(format!("levels/{stem}.toml")), entry).unwrap();
    }
    let error = |stem: &&str| format!("error\t{stem}\tscnr\tlevels/{stem}\tMissing structure data\n");
    std::fs::write(dir.join("errors.txt"), failed.iter().map(error).collect::<String>()).unwrap();
    app.imports_forget();
}

fn halo1_app(t: &Temp, maps: &[&str]) -> (App, String) {
    let mut app = app(t);
    let sources = vec![source(Kind::Halo2Xbox, "/discs/halo2.iso", &["lockout"]), source(Kind::Halo1Ce, "/discs/custom", maps)];
    let id = source_id(&sources[1]);
    let found = Found::for_test(t.0.join("disc"), Scan { sources, unknown: vec![] }, vec![]);
    app.set_content_for_shot(found.with_state(Kind::Halo2Xbox, Install::UpToDate).with_state(Kind::Halo1Ce, Install::Stale));
    (app, id)
}

/// What waits to be converted, while something else is.
fn asked(app: &App) -> Vec<What> {
    app.games.queue.iter().map(|w| w.what.clone()).collect()
}

#[test]
fn one_level_is_converted_alone_and_a_second_goes_with_it() {
    let t = Temp::new("games-one-level");
    let (mut app, [_, _, halo3]) = three(&t);
    let busy = source_id(&app.content().unwrap().scan.sources[1]);
    app.install_for_test(&busy, None);
    app.games_convert(&halo3, What::levels(["010_jungle"])).unwrap();
    app.games_convert(&halo3, What { again: true, ..What::levels(["guardian"]) }).unwrap();
    assert_eq!(asked(&app), [What { again: true, ..What::levels(["010_jungle", "guardian"]) }]);
    app.games_convert(&halo3, What::rest()).unwrap();
    assert_eq!(asked(&app).len(), 1, "asked for the rest while it waits, it still waits once");
    app.games_convert(&halo3, What::all()).unwrap();
    assert_eq!(asked(&app), [What::all()], "all of it has those two in it");
}

#[test]
fn a_level_that_is_not_there_and_a_game_done_whole_are_refused() {
    let t = Temp::new("games-no-level");
    let (mut app, [halo2, custom, _]) = three(&t);
    assert!(app.content_install_with(&custom, &What::levels(["nowhere"])).unwrap_err().contains("no level nowhere"));
    assert!(app.content_install_with(&halo2, &What::levels(["lockout"])).unwrap_err().contains("whole"));
    assert_eq!(app.games_todo(&custom, &What::rest()), [("timberland".to_owned(), Group::Multiplayer)]);
}

#[test]
fn the_rest_of_a_game_is_what_is_missing_then_what_failed() {
    let t = Temp::new("games-rest");
    let (mut app, id) = halo1_app(&t, &["timberland", "infinity", "icefields"]);
    let source = app.content_source(&id).unwrap();
    stored(&mut app, StoreGame::Halo1, "0.0.0", &["timberland"], &["icefields"]);
    assert_eq!(row(&mut app, &id).state, State::Failed);
    assert_eq!(app.games_rest(&source), What::rest(), "infinity, and timberland that an older ick made");
    let version = ark_install::converter_of(StoreGame::Halo1).unwrap();
    stored(&mut app, StoreGame::Halo1, &version, &["timberland", "infinity"], &["icefields"]);
    assert_eq!(app.games_rest(&source), What::levels(["icefields"]), "with nothing else left, only the one that failed");
    stored(&mut app, StoreGame::Halo1, &version, &["timberland", "infinity", "icefields"], &[]);
    assert_eq!((row(&mut app, &id).state, app.games_rest(&source)), (State::Ready, What::rest()), "the installer has something to look at, and no level is older for it");
}

#[test]
fn a_map_file_with_a_space_in_its_name_is_the_level_the_store_has() {
    let t = Temp::new("games-space");
    let (mut app, id) = halo1_app(&t, &["death island"]);
    stored(&mut app, StoreGame::Halo1, "0.0.0", &["death_island"], &[]);
    let level = row(&mut app, &id).levels[0].clone();
    assert_eq!((level.stem.as_str(), level.file.as_str(), level.state), ("death_island", "death island", LevelState::Older));
}

#[test]
fn the_maps_of_the_first_halo_for_windows_say_what_is_read_instead() {
    let t = Temp::new("games-pc");
    let mut app = app(&t);
    let sources = vec![source(Kind::Halo1Pc, "/discs/pc", &["bloodgulch"])];
    let id = source_id(&sources[0]);
    app.set_content_for_shot(Found::for_test(t.0.join("disc"), Scan { sources, unknown: vec![] }, vec![]));
    let row = row(&mut app, &id);
    assert!(matches!(&row.state, State::Unread(why) if why.contains("Custom Edition")), "{:?}", row.state);
    assert!(!row.converts() && row.next().is_none());
    assert!(app.content_install_with(&id, &What::all()).is_err());
}

/// A conversion of five levels, each started this many seconds in.
fn run(starts: &[(&str, u64)]) -> (Progress, Instant) {
    let from = Instant::now();
    let todo = [("a10", Group::Campaign), ("b30", Group::Campaign), ("x", Group::Multiplayer), ("y", Group::Multiplayer), ("z", Group::Multiplayer)];
    let starts = starts.iter().map(|(l, s)| ((*l).to_owned(), from + Duration::from_secs(*s))).collect();
    let todo = todo.map(|(l, g)| (l.to_owned(), g)).to_vec();
    (Progress { source: "halo1".into(), todo, starts, ..Progress::default() }, from)
}

fn left(starts: &[(&str, u64)], after: u64) -> Option<String> {
    let (p, from) = run(starts);
    time_left(&p, str::to_owned, from + Duration::from_secs(after)).map(left_words)
}

#[test]
fn how_long_is_left_is_said_from_two_levels_on() {
    assert_eq!(left(&[("a10", 0), ("b30", 300)], 310), None, "one level is too few to judge by");
    // Two of the story took five minutes each: no word yet of the others.
    assert_eq!(left(&[("a10", 0), ("b30", 300), ("x", 600)], 600).as_deref(), Some("About 15 minutes left"));
    // The first of the others took one minute, and so will the two left.
    assert_eq!(left(&[("a10", 0), ("b30", 300), ("x", 600), ("y", 660)], 660).as_deref(), Some("About 2 minutes left"));
    assert_eq!(left(&[("a10", 0), ("b30", 300), ("x", 600), ("y", 660), ("z", 720)], 900).as_deref(), Some("Nearly done"));
    // One that was done before the run is not judged by.
    assert_eq!(left(&[("old", 0), ("a10", 1), ("b30", 300)], 300), None);
    assert_eq!(left_words(Duration::from_secs(4_500)), "About 1 hour and 10 minutes left");
    assert_eq!(left_words(Duration::from_secs(7_200)), "About 2 hours left");
}

#[test]
fn the_share_is_of_the_levels_that_were_to_be_done() {
    let far = |starts: &[(&str, u64)]| far_of(&run(starts).0, str::to_owned);
    assert_eq!((far(&[]).share, far(&[("a10", 0)]).share), (None, None), "nothing is done");
    let two = far(&[("old", 0), ("a10", 1), ("b30", 2)]);
    assert_eq!((two.share, two.now.as_deref(), two.done.len()), (Some(20), Some("b30"), 2));
}

#[test]
fn halo_2s_files_come_first_and_what_stands_on_them_stops_with_them() {
    let t = Temp::new("games-base");
    let (mut app, [halo2, custom, halo3]) = three(&t);
    let found = app.content().unwrap().clone().with_state(Kind::Halo2Xbox, Install::New);
    app.set_content_for_shot(found);
    app.install_for_test(&custom, None);
    app.games_convert(&halo3, What::rest()).unwrap();
    assert_eq!(app.games_json()["waiting"], json!([halo2, halo3]));
    app.games_converted(&halo2, false);
    assert_eq!(app.games_json()["waiting"], json!([halo2]), "without them it would only fail as well");
}

#[test]
fn a_game_with_no_halo_2_says_what_it_needs() {
    let t = Temp::new("games-no-halo2");
    let mut app = app(&t);
    failed_import_fixture(&mut app);
    let id = source_id(&app.content().unwrap().scan.sources[0]);
    assert!(app.games_convert(&id, What::rest()).unwrap_err().contains("Add your Halo 2 disc first"));
}

#[test]
fn a_folder_is_added_taken_off_and_put_back() {
    let t = Temp::new("games-add");
    let mut app = app(&t);
    app.set_content_folder(t.0.join("disc"));
    let folder = custom_edition(&t.0.join("mine"), &["timberland"]);
    // One of its maps stands for the folder it is in.
    app.games_add(&folder.join("timberland.map"));
    assert_eq!(app.games_adding(), Some(folder.as_path()));
    assert!(app.content_wait(Duration::from_secs(10)));
    assert_eq!((app.games_adding(), &app.games.said), (None, &None));
    let rows = app.games_rows();
    let picked = app.games_picked(&rows).unwrap().clone();
    assert_eq!((picked.kind, &picked.path), (Some(Kind::Halo1Ce), &folder), "what was added is picked");

    app.games_take_off(&picked.id).unwrap();
    assert!(app.games_rows().iter().all(|r| r.id != picked.id), "it is off the list before the next look");
    assert!(app.content_wait(Duration::from_secs(10)));
    assert!(app.games_rows().iter().all(|r| r.id != picked.id));
    assert_eq!(app.games_taken_off(), 1);
    assert!(folder.join("timberland.map").is_file(), "nothing is taken off the disk");
    app.games_add(&folder);
    assert!(app.content_wait(Duration::from_secs(10)));
    assert_eq!((row(&mut app, &picked.id).state, app.games_taken_off()), (State::New, 0), "added again it is back");
}

#[test]
fn what_holds_no_game_says_so_and_does_not_stay() {
    let t = Temp::new("games-none");
    let mut app = app(&t);
    app.set_content_folder(t.0.join("disc"));
    let empty = t.0.join("holiday");
    std::fs::create_dir_all(&empty).unwrap();
    app.games_add(&empty);
    assert!(app.content_wait(Duration::from_secs(10)));
    assert!(matches!(&app.games.said, Some(Said::NoGame(path, _)) if *path == empty), "{:?}", app.games.said);
    assert!(app.games.list.now().places.is_empty());
}

#[test]
fn a_disc_that_went_away_keeps_its_row_and_can_be_found() {
    let t = Temp::new("games-gone");
    let mut app = app(&t);
    let was = PathBuf::from("/Volumes/Stick/halo3.iso");
    app.games_keep(|list| list.places.push(Place { path: was.clone(), kinds: vec![Kind::Halo3Xbox.slug().to_owned()] }));
    app.set_content_for_shot(Found::for_test(t.0.join("disc"), Scan::default(), vec![]).without(was.clone()));
    let gone = row(&mut app, &format!("gone:{}", was.display()));
    assert_eq!((gone.name.as_str(), &gone.state, gone.next(), gone.needs()), ("Halo 3", &State::Gone, Some(Next::Find), true));
    app.games_take_off(&gone.id).unwrap();
    assert!(app.games.list.now().places.is_empty() && app.games_taken_off() == 0, "it is forgotten, not left out");
}

#[test]
fn a_failure_is_a_sentence_with_what_to_do() {
    let (why, then) = failure(&["scnr levels/a: could not open bitmaps.map".to_owned()], false);
    assert!(why.contains("bitmaps.map") && then.starts_with("Put bitmaps.map beside it"), "{why} {then}");
    let both = "scnr x: Yoyo.map: needs bitmaps.map (4 bitmap tags) and sounds.map (3 sound tags) in one folder; none has them (looked in /discs/custom)".to_owned();
    let (why, then) = failure(std::slice::from_ref(&both), false);
    assert!(why.contains("bitmaps.map and sounds.map") && then.starts_with("Put bitmaps.map and sounds.map beside it"), "{why} {then}");
    assert_eq!(lacks(&[both]), ["bitmaps.map", "sounds.map"]);
    assert!(lacks(&["scnr levels/a: could not open bitmaps.map".to_owned()]).is_empty(), "it is there, and something else is wrong");
    let (why, _) = failure(&["shader halo3\\glass: no template".to_owned()], true);
    assert!(why.contains("glass"), "{why}");
}

#[test]
fn what_was_left_out_is_by_reason_the_errors_first() {
    let lines = |all: &[&str]| all.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
    let losses = lines(&["effe a\\b: no such particle.", "effe a\\c: no such particle"]);
    let errors = lines(&["shad a\\d: no template"]);
    let all = reasons(errors.iter(), losses.iter());
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all[0].error && all[0].why == "No template");
    assert_eq!((all[1].error, all[1].of.len()), (false, 2), "the same reason is one, with or without its full stop");
}

#[test]
fn a_group_has_its_own_game_first_and_its_added_levels_after_it() {
    let t = Temp::new("games-order");
    let mut app = app(&t);
    let sources = vec![
        source(Kind::Halo2Vista, "/discs/a-windows", &["needle"]),
        source(Kind::Halo2XboxDlc, "/discs/b-downloaded", &["derelict"]),
        source(Kind::Halo1Ce, "/discs/c-custom", &["timberland"]),
        source(Kind::MapPack, "/discs/d-pack.iso", &["street_sweeper"]),
        source(Kind::Halo3XboxDlc, "/discs/e-downloaded", &["warehouse"]),
        source(Kind::Halo1Xbox, "/discs/halo.iso", &["bloodgulch"]),
        source(Kind::Halo2Xbox, "/discs/halo2.iso", &["lockout"]),
        source(Kind::Halo3Xbox, "/discs/halo3.iso", &["010_jungle"]),
    ];
    app.set_content_for_shot(Found::for_test(t.0.join("disc"), Scan { sources, unknown: vec![] }, vec![]));
    let rows = app.games_rows();
    let of = |game: Game| rows.iter().filter(|r| r.game == Some(game)).filter_map(|r| r.kind).collect::<Vec<_>>();
    assert_eq!(of(Game::Halo2), [Kind::Halo2Xbox, Kind::MapPack, Kind::Halo2XboxDlc, Kind::Halo2Vista]);
    assert_eq!(of(Game::Halo1), [Kind::Halo1Xbox, Kind::Halo1Ce]);
    assert_eq!(of(Game::Halo3), [Kind::Halo3Xbox, Kind::Halo3XboxDlc]);
    assert_eq!(app.games_picked(&rows).and_then(|r| r.kind), Some(Kind::Halo2Xbox), "with nothing to do, the first");
}

#[test]
fn what_needs_somebody_is_picked_first_until_another_is() {
    let t = Temp::new("games-first-pick");
    let (mut app, [halo2, _, halo3]) = three(&t);
    stored(&mut app, StoreGame::Halo3, "0.0.0", &[], &["010_jungle"]);
    let rows = app.games_rows();
    assert_eq!(app.games_picked(&rows).map(|r| &r.id), Some(&halo3));
    app.games_pick(&halo2);
    assert_eq!(app.games_picked(&rows).map(|r| &r.id), Some(&halo2));
}

#[test]
fn a_level_has_its_games_name_and_keeps_its_files() {
    let t = Temp::new("games-names");
    let mut app = app(&t);
    let windows = PathBuf::from("/discs/windows");
    let custom = PathBuf::from("/discs/custom");
    let sources = vec![
        source(Kind::Halo2Vista, &windows, &["needle", "street_sweeper"]),
        source(Kind::Halo1Ce, &custom, &["timberland", "yoyorast island v2"]),
        source(Kind::Halo3XboxDlc, "/discs/more", &["warehouse"]),
    ];
    let ids = [0, 1, 2].map(|n: usize| source_id(&sources[n]));
    app.set_content_for_shot(Found::for_test(t.0.join("disc"), Scan { sources, unknown: vec![] }, vec![]));
    let titles = |app: &mut App, id: &str| {
        let mut all: Vec<(String, String)> = row(app, id).levels.into_iter().map(|l| (l.file, l.title)).collect();
        all.sort();
        all
    };
    let pairs = |all: &[(&str, &str)]| all.iter().map(|(f, t)| ((*f).to_owned(), (*t).to_owned())).collect::<Vec<_>>();
    assert_eq!(titles(&mut app, &ids[0]), pairs(&[("needle", "needle"), ("street_sweeper", "street_sweeper")]), "until its file was read");

    let named = |name: &str| Seen { name: Some(name.to_owned()), picture: None };
    app.level_seen_for_test(&windows, "needle", named("Uplift"));
    app.level_seen_for_test(&windows, "street_sweeper", named("District"));
    app.level_seen_for_test(&custom, "yoyorast island v2", named("Yoyorast Island V2"));
    assert_eq!(titles(&mut app, &ids[0]), pairs(&[("needle", "Uplift"), ("street_sweeper", "District")]));
    assert_eq!(titles(&mut app, &ids[1]), pairs(&[("timberland", "Timberland"), ("yoyorast island v2", "Yoyorast Island V2")]));
    assert_eq!(titles(&mut app, &ids[2]), pairs(&[("warehouse", "Foundry")]));
    let windows = row(&mut app, &ids[0]);
    assert!(windows.fits("uplift") && windows.fits("needle"), "it is found by either name");
}
