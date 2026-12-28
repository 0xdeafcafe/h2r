//! Films & Screenshots' document: the scan of the data roots, the header
//! read, the order and search, the screenshot text and the film player's
//! jump progress (docs/apps/studio/films.md).

use std::path::Path;
use std::time::Instant;

use agent_proto::theater::{SeekInfo, SeekSource, State};
use serde_json::json;

use super::*;

/// A film file at `path` on `map`, `length_ticks` long, with two players.
pub(crate) fn write_film(path: &Path, map: &str, length_ticks: u64) {
    let header: film::Header = serde_json::from_value(json!({
        "version": 1,
        "meta": {
            "id": path.file_stem().unwrap().to_string_lossy(),
            "map": format!("scenarios\\multi\\{map}\\{map}"),
            "variant": "slayer",
            "started_ms": 1_765_000_000_000u64 + length_ticks,
            "length_ticks": length_ticks,
            "players": [
                {"name": "Chief", "team": 0, "score": 15},
                {"name": "Arbiter", "team": 1, "score": 12},
            ],
            "source": "Local",
            "image_stamp": "test",
        },
        "title_id": 0x4d53_0064u32,
        "xbe_sha256": "test",
        "epoch_100ns": 0,
        "lease_id": null,
        "xnet_addr": "127.0.0.1:3074",
        "transfers_per_slice": 10,
        "lobby": false,
        "lobby_machine_start": true,
        "host_bots": false,
        "telemetry": false,
        "live_service": false,
        "features": "",
    }))
    .expect("a film header");
    let file = std::fs::File::create(path).unwrap();
    film::Writer::new(file, &header).unwrap().finish().unwrap();
}

/// A `w` by `h` grey PNG at `path` carrying `texts`.
pub(crate) fn write_png(path: &Path, w: u32, h: u32, texts: &[(String, String)]) {
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        writer.write_image_data(&vec![128u8; (w * h * 4) as usize]).unwrap();
    }
    let bytes = if texts.is_empty() { bytes } else { png_meta::with_texts(&bytes, texts).unwrap() };
    std::fs::write(path, bytes).unwrap();
}

fn root() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("films/screenshots")).unwrap();
    std::fs::create_dir_all(dir.path().join("screenshots")).unwrap();
    dir
}

#[test]
fn a_film_lists_from_its_header() {
    let dir = root();
    let path = dir.path().join("films/auto-1.h2film");
    write_film(&path, "lockout", 30 * 125);
    let row = read_film(&path, dir.path());
    assert_eq!(row.problem, None);
    assert_eq!(row.map, "lockout", "the map's folders are cut");
    assert_eq!(row.variant, "slayer");
    assert_eq!(row.length_ticks, 3750);
    assert_eq!(row.seconds(), 125.0);
    assert_eq!(row.players.len(), 2);
    assert_eq!(row.players[0].name, "Chief");
    assert!(row.bytes > 0);
    assert_eq!(row.json()["length_s"], 125.0);
}

/// A film recorded before the hooks the last game on its root ran is
/// retired with the reason and is not started; one on those hooks, or a
/// root no game has run on, has no reason.
#[test]
fn a_film_older_than_the_installed_hooks_is_retired_and_does_not_open() {
    let dir = root();
    let path = dir.path().join("films/old.h2film");
    write_film(&path, "lockout", 30);
    let mut entry = film::LibraryEntry::read(&path).unwrap();
    entry.version = 3;
    entry.simulation_hooks = Some("hooks A".into());
    assert_eq!(retired(&entry, dir.path()), None, "no game has run on this root");
    film::installed::write_hooks(dir.path(), "hooks A");
    assert_eq!(retired(&entry, dir.path()), None, "recorded on these hooks");
    film::installed::write_hooks(dir.path(), "hooks B");
    assert_eq!(retired(&entry, dir.path()).as_deref(), Some(film::installed::OLDER_HOOKS));

    let mut row = read_film(&path, dir.path());
    row.retired = Some(film::installed::OLDER_HOOKS.into());
    assert_eq!(row.json()["retired"], film::installed::OLDER_HOOKS);
    let mut app = crate::App::default();
    app.films.films = vec![row];
    app.open_film(&path);
    assert!(app.pairing.requests.is_empty(), "an older film is not started");
    assert_eq!(app.films.notice.as_deref(), Some(film::installed::OLDER_HOOKS));
    assert_eq!(app.films.selected(), Some(&Key::File(path)));
}

#[test]
fn an_unreadable_film_still_lists_with_why() {
    let dir = root();
    let path = dir.path().join("films/broken.h2film");
    std::fs::write(&path, b"not a film").unwrap();
    let row = read_film(&path, dir.path());
    assert!(row.problem.is_some());
    assert_eq!(row.id, "broken");
}

#[test]
fn the_scan_reads_both_screenshot_folders_and_only_films() {
    let dir = root();
    write_film(&dir.path().join("films/a.h2film"), "lockout", 300);
    std::fs::write(dir.path().join("films/a.h2stats"), b"stats").unwrap();
    std::fs::write(dir.path().join("films/old.h2f"), b"old").unwrap();
    write_png(&dir.path().join("screenshots/h2-1765000000000000000.png"), 8, 4, &[]);
    write_png(&dir.path().join("films/screenshots/film-1.png"), 8, 4, &[]);
    let scan = scan(&[dir.path().to_owned()]);
    assert_eq!(scan.films.len(), 1);
    assert_eq!(scan.shots.len(), 2);
    // A film's size counts its stats.
    assert_eq!(scan.films[0].bytes, size_of(&dir.path().join("films/a.h2film")) + 5);
    // The game's own names carry the time they were taken, in nanoseconds.
    let game = scan.shots.iter().find(|s| s.path.ends_with("h2-1765000000000000000.png")).unwrap();
    assert_eq!(game.taken_ms, 1_765_000_000_000);
    assert_eq!((game.width, game.height), (8, 4));
}

#[test]
fn the_roots_are_the_active_one_and_its_siblings_that_exist() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let vr = dir.path().join("data-vr");
    std::fs::create_dir_all(&data).unwrap();
    assert_eq!(data_roots(&data), vec![data.clone()]);
    std::fs::create_dir_all(&vr).unwrap();
    assert_eq!(data_roots(&data), vec![data.clone(), vr.clone()]);
    assert_eq!(data_roots(&vr), vec![vr.clone(), data.clone()]);
    let other = dir.path().join("custom");
    std::fs::create_dir_all(&other).unwrap();
    assert_eq!(data_roots(&other), vec![other.clone(), data, vr]);
}

#[test]
fn search_kind_and_sort_shape_the_rows() {
    let dir = root();
    write_film(&dir.path().join("films/short.h2film"), "lockout", 300);
    write_film(&dir.path().join("films/long.h2film"), "ascension", 9000);
    let texts = ShotMeta { map: Some("zanzibar".into()), ..ShotMeta::default() }.texts();
    write_png(&dir.path().join("screenshots/h2-1.png"), 2, 2, &texts);
    let mut films = Films::default();
    films.take(scan(&[dir.path().to_owned()]));
    assert_eq!(films.counts(), [3, 2, 1]);
    films.sort = Sort::Longest;
    let first = films.items()[0].path().to_owned();
    assert!(first.ends_with("long.h2film"));
    films.sort = Sort::Map;
    let maps: Vec<String> = films.items().iter().map(|i| i.map().to_owned()).collect();
    assert_eq!(maps, ["ascension", "lockout", "zanzibar"]);
    films.search = "chief LOCKOUT".into();
    assert_eq!(films.items().len(), 1);
    films.search = "zanzibar".into();
    films.kind = Kind::Films;
    assert!(films.items().is_empty());
    films.kind = Kind::Shots;
    assert_eq!(films.items().len(), 1);
    assert_eq!(Sort::parse("longest"), Some(Sort::Longest));
    assert_eq!(Sort::parse("colour"), None);
}

#[test]
fn delete_takes_the_films_stats_and_asks_for_a_listed_file() {
    let dir = root();
    let path = dir.path().join("films/a.h2film");
    write_film(&path, "lockout", 300);
    std::fs::write(dir.path().join("films/a.h2stats"), b"stats").unwrap();
    let shot = dir.path().join("screenshots/h2-1.png");
    write_png(&shot, 2, 2, &[]);
    let mut films = Films::default();
    films.take(scan(&[dir.path().to_owned()]));
    assert!(films.delete(&dir.path().join("films/other.h2film")).is_err());
    // A film playing is not deleted from under its player.
    films.player.film = films.film(&path).cloned();
    films.player.phase = Phase::Playing;
    assert!(films.delete(&path).is_err());
    films.player.phase = Phase::Idle;
    films.delete(&path).unwrap();
    assert!(!path.exists());
    assert!(!dir.path().join("films/a.h2stats").exists());
    films.delete(&shot).unwrap();
    assert!(!shot.exists());
    assert_eq!(films.counts(), [0, 0, 0]);
}

#[test]
fn a_screenshot_keeps_its_map_camera_tick_and_film() {
    let dir = root();
    let path = dir.path().join("films/screenshots/film-1.png");
    write_png(&path, 4, 4, &[]);
    let pose = Pose { position: [1.5, -2.25, 3.0], yaw: 0.5, pitch: -0.1, fov: 70.0 };
    let meta = ShotMeta { map: Some("lockout".into()), camera: Some(pose), tick: Some(120), film: Some("/films/a.h2film".into()) };
    png_meta::write(&path, &meta.texts()).unwrap();
    // Written twice: the keys are replaced, not repeated.
    png_meta::write(&path, &meta.texts()).unwrap();
    let read = png_meta::read(&path).unwrap();
    assert_eq!(read.texts.iter().filter(|(k, _)| k == png_meta::MAP).count(), 1);
    let row = read_shot(&path, dir.path()).unwrap();
    assert_eq!(row.meta, meta);
    assert!(row.placeable());
    // The picture still decodes.
    let pic = decode(&path, false).unwrap();
    assert_eq!((pic.width, pic.height), (4, 4));
}

#[test]
fn a_pose_reads_back_and_refuses_a_short_or_broken_line() {
    let pose = Pose { position: [10.0, 20.0, -3.5], yaw: 1.25, pitch: 0.2, fov: 78.0 };
    assert_eq!(Pose::parse(&pose.text()), Some(pose));
    assert_eq!(Pose::parse("1,2,3"), None);
    assert_eq!(Pose::parse("1,2,3,4,5,NaN"), None);
}

#[test]
fn the_editor_camera_looks_along_the_pictures_direction() {
    let pose = Pose { position: [10.0, 0.0, 5.0], yaw: 0.0, pitch: 0.0, fov: 70.0 };
    let cam = editor_camera(&pose, scenario_edit::geometry::Camera::default());
    // Looking along +x: the target is ahead of the eye.
    assert!(cam.target[0] > 10.0);
    assert!((cam.target[1]).abs() < 1e-4 && (cam.target[2] - 5.0).abs() < 1e-4);
}

fn state(tick: u64, seek: Option<(u64, u64, SeekSource)>) -> State {
    serde_json::from_value(json!({
        "id": "f",
        "tick": tick,
        "length_ticks": 3000,
        "paused": false,
        "speed": 1.0,
        "seeking": seek.is_some(),
        "camera": "follow",
        "kills": [],
        "seek": seek.map(|(target, remaining, source)| SeekInfo {
            target,
            from_tick: tick,
            source,
            requested: None,
            remaining_ticks: remaining,
            restore_ms: None,
        }),
    }))
    .expect("a theater state")
}

#[test]
fn a_jump_back_reads_as_progress_not_a_problem() {
    let mut player = Player::default();
    let now = Instant::now();
    player.take_state(state(900, Some((600, 600, SeekSource::Boot))), now);
    let s = player.seeking().unwrap();
    assert_eq!(s.progress, 0.0);
    assert_eq!(s.line(30), "Starting the film's game again and running to 0:20");
    player.take_state(state(300, Some((600, 150, SeekSource::Boot))), now);
    let s = player.seeking().unwrap();
    assert!((s.progress - 0.75).abs() < 1e-6, "{}", s.progress);
    player.take_state(state(600, None), now);
    assert_eq!(player.seeking(), None);
    assert_eq!(player.phase, Phase::Playing);
    assert_eq!(player.position(), (600, 3000));
    assert_eq!(player.json()["phase"], "playing");
}

#[test]
fn film_ops_go_out_as_theater_calls() {
    assert_eq!(FilmOp::Seek(90).method(), Some(agent_proto::theater::SEEK));
    assert_eq!(FilmOp::Seek(90).params(), json!({"tick": 90}));
    assert_eq!(FilmOp::Open("a".into(), None).method(), None);
    let free = CameraRequest { mode: CameraMode::Free, player: None, look: [0.1, 0.0], movement: [0.0; 3] };
    assert_eq!(FilmOp::Camera(free).params(), json!({"mode": "free", "look": [0.1f32, 0.0f32]}));
    let follow = CameraRequest::mode(CameraMode::FirstPerson, Some("Chief".into()));
    assert_eq!(FilmOp::Camera(follow).params(), json!({"mode": "first-person", "player": "Chief"}));
}

#[test]
fn clocks_sizes_and_words_read_as_people_say_them() {
    assert_eq!(clock(125.0), "2:05");
    assert_eq!(clock(3725.0), "1:02:05");
    assert_eq!(size_line(1536), "2 KB");
    assert_eq!(size_line(38_700_000), "38.7 MB");
    assert_eq!(title_words("zanzibar"), "Zanzibar");
}

#[test]
fn opening_a_film_confirms_only_the_game_that_would_be_replaced() {
    use crate::play::session::Origin;
    use agent_proto::Endpoint;
    let dir = root();
    let path = dir.path().join("films/watch.h2film");
    write_film(&path, "lockout", 30);
    let mut app = crate::App::default();
    app.films.scanned = true;
    let socket = Endpoint::Unix(dir.path().join("game.sock"));
    app.pairing.resolver.begin(Origin::Launched, socket.clone(), Some(1)).unwrap();
    app.open_film(&path);
    let (_, first) = app.films.confirm_watch.take().unwrap();
    assert!(app.pairing.requests.is_empty());
    assert!(app.films.player.film.is_none());
    app.pairing.resolver.end();
    app.pairing.resolver.begin(Origin::Launched, socket.clone(), Some(2)).unwrap();
    app.request_film(&path, Some(first));
    assert!(app.pairing.requests.is_empty());
    let (_, second) = app.films.confirm_watch.take().unwrap();
    assert_ne!(first, second);
    app.request_film(&path, Some(second));
    assert_eq!(app.pairing.requests.len(), 1);
    app.films.film_session = Some(second);
    app.open_film(&path);
    assert!(app.films.confirm_watch.is_none(), "another film can play directly");
    assert_eq!(app.pairing.requests.len(), 2);
    app.pairing.resolver.end();
    app.pairing.resolver.begin(Origin::Connected, socket, Some(3)).unwrap();
    app.open_film(&path);
    assert!(app.films.confirm_watch.is_none());
    assert_eq!(app.pairing.requests.len(), 2, "external game is protected");
}

/// A clip of the film `film` as Theater saves it.
fn theater_clip(film: &str, from: u64, to: u64, title: &str) -> Clip {
    Clip { film: film.into(), from_tick: from, to_tick: to, title: title.into() }
}

#[test]
fn clips_come_from_theaters_list_with_their_films_resolved() {
    let dir = root();
    write_film(&dir.path().join("films/match.h2film"), "lockout", 3000);
    // Theater's own writer: Studio reads the same file.
    boot::theater_ui::adapter::update_clips(&clips_file(dir.path()), |clips| {
        clips.push(theater_clip("match", 300, 900, "Clip 1"));
        clips.push(theater_clip("match", 2900, 3300, "Too long"));
        clips.push(theater_clip("gone", 30, 60, "Orphan"));
    })
    .unwrap();
    let scan = scan(&[dir.path().to_owned()]);
    assert_eq!(scan.clips.len(), 3);
    let ok = scan.clips.iter().find(|c| c.clip.title == "Clip 1").unwrap();
    assert_eq!(ok.problem, None);
    assert_eq!(ok.film_path.as_deref(), Some(dir.path().join("films/match.h2film").as_path()));
    assert_eq!(ok.map, "lockout");
    assert_eq!(ok.seconds(), 20.0);
    assert_eq!(ok.json()["from_s"], 10.0);
    let long = scan.clips.iter().find(|c| c.clip.title == "Too long").unwrap();
    assert!(long.problem.as_deref().unwrap().contains("after the film's end"), "{long:?}");
    let orphan = scan.clips.iter().find(|c| c.clip.title == "Orphan").unwrap();
    assert!(orphan.film_path.is_none());
    assert!(orphan.problem.as_deref().unwrap().contains("not in"), "{orphan:?}");
    // A film is found by its clips' titles.
    let mut films = Films::default();
    films.take(scan);
    films.search = "too long".into();
    assert_eq!(films.items().len(), 1);
    films.search = "orphan".into();
    assert!(films.items().is_empty(), "the orphan clip names no listed film");
    assert_eq!(films.find_clips("orphan").len(), 1);
    assert_eq!(films.find_clips("").len(), 3);
}

#[test]
fn a_clip_is_made_renamed_and_deleted_in_theaters_list() {
    let dir = root();
    let path = dir.path().join("films/match.h2film");
    write_film(&path, "lockout", 3000);
    let mut films = Films::default();
    films.take(scan(&[dir.path().to_owned()]));
    let made = films.add_clip(&path, 300, 600, None).unwrap();
    assert_eq!(made.clip.title, "Clip 1", "Theater's own name");
    let named = films.add_clip(&path, 900, 1200, Some(" Triple kill ")).unwrap();
    assert_eq!(named.clip.title, "Triple kill");
    assert!(films.add_clip(&path, 300, 600, Some("again")).unwrap_err().contains("already a clip"));
    assert!(films.add_clip(&path, 600, 600, None).is_err(), "an empty range");
    assert!(films.add_clip(&path, 2000, 3001, None).is_err(), "past the end");
    // Theater reads what Studio wrote.
    let listed = boot::theater_ui::adapter::load_clips(&clips_file(dir.path())).unwrap();
    assert_eq!(listed.len(), 2);
    let root = dir.path().to_owned();
    let renamed = films.rename_clip(&root, &made.clip, "Opening").unwrap();
    assert_eq!(renamed.title(), "Opening");
    assert!(films.rename_clip(&root, &made.clip, "  ").is_err());
    films.delete_clip(&root, &made.clip).unwrap();
    assert!(films.delete_clip(&root, &made.clip).unwrap_err().contains("No clip"));
    assert_eq!(films.clips.len(), 1);
    // The list is read again after a restart.
    let mut again = Films::default();
    again.take(scan(&[root]));
    assert_eq!(again.clips.len(), 1);
    assert_eq!(again.clips[0].title(), "Triple kill");
    assert!(path.is_file(), "the film stays");
}

fn paused_state(tick: u64, paused: bool) -> State {
    let mut s = state(tick, None);
    s.paused = paused;
    s
}

#[test]
fn a_clip_seeks_to_its_in_and_pauses_at_its_out() {
    let mut player = Player::default();
    let row = ClipRow {
        root: "r".into(),
        clip: theater_clip("f", 300, 600, "Clip 1"),
        film_path: Some("r/films/f.h2film".into()),
        map: "lockout".into(),
        tps: 30,
        problem: None,
    };
    player.clip = Some(ClipPlay::of(&row));
    let now = Instant::now();
    player.take_state(paused_state(0, false), now);
    assert_eq!(player.clip_step(), Some(FilmOp::Seek(300)), "the first state seeks to the in");
    player.take_state(state(0, Some((300, 300, SeekSource::Forward))), now);
    assert_eq!(player.clip_step(), None, "no stop while the jump runs");
    player.take_state(paused_state(450, false), now);
    assert_eq!(player.clip_step(), None);
    player.take_state(paused_state(601, false), now);
    assert_eq!(player.clip_step(), Some(FilmOp::Pause), "the out pauses it");
    assert!(player.clip.as_ref().unwrap().ended);
    player.take_state(paused_state(602, true), now);
    assert_eq!(player.clip_step(), None, "paused once");
    assert_eq!(player.json()["clip"]["ended"], true);
    assert_eq!(player.replay_clip(), vec![FilmOp::Seek(300), FilmOp::Play]);
    player.take_state(paused_state(310, false), now);
    assert_eq!(player.clip_step(), None);
    player.take_state(paused_state(600, false), now);
    assert_eq!(player.clip_step(), Some(FilmOp::Pause), "armed again");
}

#[test]
fn opening_a_clip_opens_its_film_with_the_range() {
    let dir = root();
    let path = dir.path().join("films/match.h2film");
    write_film(&path, "lockout", 3000);
    let mut app = crate::App::default();
    app.films.take(scan(&[dir.path().to_owned()]));
    let made = app.films.add_clip(&path, 300, 600, None).unwrap();
    app.open_clip(&made).unwrap();
    assert_eq!(app.pairing.requests.len(), 1);
    assert_eq!(app.films.selected(), Some(&Key::of_clip(&made)), "the inspector keeps the playing clip");
    let clip = app.films.player.clip.as_ref().expect("the player has the range");
    assert_eq!((clip.clip.from_tick, clip.clip.to_tick), (300, 600));
    assert_eq!(app.films.player.phase, Phase::Starting);
    // A plain film open drops the range.
    app.open_film(&path);
    assert!(app.films.player.clip.is_none());
    // A clip whose film is gone does not open.
    let mut orphan = made.clone();
    orphan.film_path = None;
    orphan.problem = Some("gone".into());
    assert_eq!(app.open_clip(&orphan).unwrap_err(), "gone");
}

/// Two films, a screenshot and a clip, read into a page.
fn page_of(dir: &Path) -> (Films, PathBuf) {
    let path = dir.join("films/match.h2film");
    write_film(&path, "lockout", 3000);
    write_film(&dir.join("films/later.h2film"), "ascension", 9000);
    let texts = ShotMeta { map: Some("zanzibar".into()), ..ShotMeta::default() }.texts();
    write_png(&dir.join("screenshots/h2-1.png"), 2, 2, &texts);
    let mut films = Films::default();
    films.take(scan(&[dir.to_owned()]));
    films.roots = vec![dir.to_owned()];
    films.add_clip(&path, 300, 600, None).unwrap();
    (films, path)
}

#[test]
fn the_page_is_narrowed_to_a_level_a_player_and_a_folder() {
    let dir = root();
    let (mut films, _) = page_of(dir.path());
    let facets = films.facets();
    assert_eq!(facets.maps, [("ascension".to_owned(), 1), ("lockout".to_owned(), 1), ("zanzibar".to_owned(), 1)]);
    assert_eq!(facets.players, [("Arbiter".to_owned(), 2), ("Chief".to_owned(), 2)]);
    assert_eq!(facets.roots, [(dir.path().to_owned(), 3)]);
    films.only.map = Some("lockout".into());
    assert_eq!(films.items().len(), 1);
    assert_eq!(films.facets(), facets, "the lists stay as they were, to pick another");
    films.only = Only { player: Some("Chief".into()), ..Only::default() };
    assert_eq!(films.items().len(), 2, "a screenshot says no player");
    films.kind = Kind::Clips;
    assert_eq!(films.items().len(), 1, "a clip has its film's players");
    assert_eq!((films.count(Kind::All), films.count(Kind::Clips)), (3, 1));
    films.only = Only { root: Some("/elsewhere".into()), ..Only::default() };
    assert!(films.items().is_empty());
}

#[test]
fn more_than_one_is_picked_and_what_is_gone_is_not() {
    let dir = root();
    let (mut films, path) = page_of(dir.path());
    films.sort = Sort::Map;
    let keys: Vec<Key> = films.items().iter().map(Item::key).collect();
    films.pick(Some(keys[0].clone()));
    films.pick_to(keys[2].clone());
    assert_eq!(films.picked().len(), 3);
    assert_eq!(films.selected(), Some(&keys[0]), "a range goes from the one picked before");
    films.pick_also(keys[2].clone());
    assert_eq!(films.picked().len(), 2);
    films.pick(Some(Key::File(path.clone())));
    films.pick_also(keys[0].clone());
    films.delete(&path).unwrap();
    assert_eq!(films.picked().iter().collect::<Vec<_>>(), [&keys[0]]);
    assert_eq!(films.selected(), Some(&keys[0]));
}

#[test]
fn a_clip_is_trimmed_and_its_edits_are_undone() {
    let dir = root();
    let (mut films, _) = page_of(dir.path());
    let root = dir.path().to_owned();
    let made = films.clips[0].clone();
    films.pick(Some(Key::of_clip(&made)));
    assert!(films.trim_clip(&root, &made.clip, 600, 300).is_err(), "it ends before it starts");
    assert!(films.trim_clip(&root, &made.clip, 300, 3001).is_err(), "past the film's end");
    let trimmed = films.trim_clip(&root, &made.clip, 240, 660).unwrap();
    assert_eq!((trimmed.clip.from_tick, trimmed.clip.to_tick), (240, 660));
    assert_eq!(trimmed.title(), made.title(), "it keeps its name");
    assert_eq!(films.selected(), Some(&Key::of_clip(&trimmed)), "and stays picked");
    assert_eq!(films.can_step(), (true, false));
    films.step(true).unwrap();
    assert_eq!(films.clips[0].clip, made.clip);
    assert_eq!(films.selected(), Some(&Key::of_clip(&made)));
    films.step(false).unwrap();
    assert_eq!(films.selected(), Some(&Key::of_clip(&trimmed)));
    assert_eq!(films.clips[0].clip, trimmed.clip);
    // Deleted, and put back.
    films.delete_clip(&root, &trimmed.clip).unwrap();
    assert!(films.clips.is_empty());
    films.step(true).unwrap();
    assert_eq!(films.clips[0].clip, trimmed.clip);
    // Theater saves one of its own: no step is taken over it.
    boot::theater_ui::adapter::update_clips(&clips_file(&root), |clips| clips.push(theater_clip("match", 900, 1200, "Its own"))).unwrap();
    assert!(films.step(true).unwrap_err().contains("Theater has changed"));
    assert_eq!(films.clips.len(), 2, "and the page has both");
    assert_eq!(films.can_step(), (false, false));
}

#[test]
fn a_heading_is_the_day_or_the_level() {
    let dir = root();
    let (mut films, _) = page_of(dir.path());
    films.sort = Sort::Map;
    let heads = |films: &Films| films.items().iter().map(|i| films.heading(i, 1_765_000_000_000)).collect::<Vec<_>>();
    assert_eq!(heads(&films), ["Ascension", "Lockout", "Zanzibar"]);
    films.sort = Sort::Newest;
    assert!(heads(&films).iter().all(|h| !h.is_empty()));
    films.sort = Sort::Largest;
    assert!(heads(&films).iter().all(String::is_empty));
}
