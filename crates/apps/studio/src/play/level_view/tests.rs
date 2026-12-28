//! What Studio keeps for the renderer's process, and a Play that waits.

use super::super::pair::GAME_NEVER;
use sky_edit::Veils;

use super::super::testing::Temp;
use super::*;

fn job(name: &str) -> Job {
    Job {
        params: OpenParams {
            name: name.into(),
            map: format!("{name}.map").into(),
            region: None,
            store: None,
            shared: None,
            discs: Vec::new(),
            bakes: None,
            custom: false,
            objects: Vec::new(),
            keep: false,
        },
        bytes: None,
    }
}

/// Things wait for a process that is reading: the newest of each goes, and
/// an open takes nothing of the level before it along.
#[test]
fn the_newest_of_each_thing_waits_and_an_open_drops_the_last_levels() {
    let mut wanted = Wanted::default();
    assert!(!wanted.any());
    let ground = Some((1, Laid::default()));
    wanted.merge(Wanted { size: Some([640, 480]), pose: Some(json!(1)), place: Some((1, Vec::new())), ground, ..Default::default() });
    wanted.merge(Wanted { size: Some([800, 600]), ..Default::default() });
    assert_eq!((wanted.size, &wanted.pose), (Some([800, 600]), &Some(json!(1))));
    wanted.merge(Wanted { open: Some((2, job("lockout"))), ..Default::default() });
    assert!(wanted.place.is_none() && wanted.pose.is_none() && wanted.ground.is_none());
    assert_eq!(wanted.size, Some([800, 600]), "the pane is the same");
    wanted.merge(Wanted { pose: Some(json!(2)), ..Default::default() });
    assert!(wanted.open.as_ref().is_some_and(|(world, _)| *world == 2), "a pose leaves the open");
    assert!(wanted.any());
    let eye = ::level_view::wire::Eye { at: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], lens: [-1.0, 1.0, 1.0, -1.0] };
    wanted.merge(Wanted { eyes: Some(vec![eye; 2]), ..Default::default() });
    wanted.merge(Wanted { eyes: Some(Vec::new()), ..Default::default() });
    assert_eq!(wanted.eyes, Some(Vec::new()), "no lenses is an answer too");
    wanted.merge(Wanted { open: Some((3, job("lockout"))), ..Default::default() });
    assert_eq!(wanted.eyes, None, "an open clears them");
}

/// A page's lenses set the picture's size, are told once, and go when the
/// page does.
#[test]
fn a_page_looks_through_lenses_for_as_long_as_it_asks() {
    let now = Instant::now();
    let mut view = LevelView::default();
    assert!(view.by_camera() && view.through().is_none());
    view.look_through(Vec::new(), None, [640, 360], now);
    assert_eq!(view.lenses.as_ref().map(|l| l.size), Some([640, 360]));
    assert!(view.sent.eyes.is_empty(), "nothing is open to look at");
    assert!(view.through().is_none());
}

/// What the map wears goes with its level, its picture and its water as
/// files the process reads.
#[test]
fn what_the_map_wears_crosses_as_files() {
    use level_picture::dress::{Dome, Dressing, Falls, Pool};
    let t = Temp::new("level-view-dress");
    let pool = Pool { colour: [0.1; 3], clarity: 2.0, ripples: 0.0, shine: 0.0, waves: [0.0; 2], shore: [0.0; 2], corners: vec![[0.0; 5]; 3], triangles: vec![[0, 1, 2]] };
    let falls = Falls { sky: sky_edit::Sky::default(), tags: "tags".into() };
    let worn = Dressing {
        sky: Some(Dome { width: 2, height: 1, rgba: vec![7; 8] }),

        water: vec![pool.clone()],
        weather: Some(falls.clone()),
    };
    let worn = Worn(Some(Arc::new(worn)));
    let params = dress(&t.0, 4, &worn).unwrap();
    assert_eq!(params.serial, 4);
    assert_eq!(std::fs::read(params.sky.unwrap().file).unwrap(), [7; 8]);
    let water: Vec<Pool> = serde_json::from_slice(&std::fs::read(params.water.unwrap()).unwrap()).unwrap();
    assert_eq!(water, [pool]);
    let weather: Falls = serde_json::from_slice(&std::fs::read(params.weather.unwrap()).unwrap()).unwrap();
    assert_eq!(weather, falls);
    assert_eq!(dress(&t.0, 5, &Worn::default()).unwrap(), DressParams { serial: 5, ..Default::default() });

    let mut wanted = Wanted { dress: Some((1, worn)), ..Default::default() };
    assert!(wanted.tells());
    let clear = Haze { veils: Some(Arc::new(Veils::default())), mist: None };
    let mut hazy = Wanted { air: Some((1, clear)), ..Default::default() };
    assert!(hazy.tells(), "clear air is not the level's own");
    hazy.merge(Wanted { air: Some((1, Haze::default())), ..Default::default() });
    assert_eq!(hazy.air, Some((1, Haze::default())), "its own again");
    wanted.merge(hazy);
    wanted.merge(Wanted { open: Some((2, job("lockout"))), ..Default::default() });
    assert!(wanted.dress.is_none() && wanted.air.is_none(), "another level wears its own");
}

/// The styles of the level's own water are told, the newest alone, and go
/// with their level.
#[test]
fn the_levels_own_water_is_told_its_styles() {
    let styles = |style: &str| BTreeMap::from([("bsp:000000af:3".to_owned(), style.to_owned())]);
    let mut wanted = Wanted { water: Some((1, styles("halo1"))), ..Default::default() };
    assert!(wanted.tells());
    wanted.merge(Wanted { pose: Some(json!(1)), ..Default::default() });
    assert_eq!(wanted.water, Some((1, styles("halo1"))));
    wanted.merge(Wanted { water: Some((1, BTreeMap::new())), ..Default::default() });
    assert_eq!(wanted.water, Some((1, BTreeMap::new())), "no style is an answer too");
    wanted.merge(Wanted { open: Some((2, job("lockout"))), ..Default::default() });
    assert_eq!(wanted.water, None, "another level has its own");
}

/// The open level's edited copy leaves what waits for the level.
#[test]
fn an_edited_copy_keeps_the_levels_camera_placements_and_images() {
    let mut copy = job("lockout");
    copy.params.keep = true;
    let painting = |shade| Some(Painting { width: 1, height: 1, rgba: vec![shade; 4] });
    let mut wanted = Wanted {
        place: Some((1, Vec::new())),
        pose: Some(json!(1)),
        images: BTreeMap::from([(5, painting(1)), (6, painting(1))]),
        ..Default::default()
    };
    wanted.merge(Wanted { open: Some((1, copy)), images: BTreeMap::from([(5, painting(2)), (6, None)]), ..Default::default() });
    assert!(wanted.place.is_some() && wanted.pose.is_some());
    assert_eq!(wanted.images[&5].as_ref().unwrap().rgba, [2; 4]);
    assert!(wanted.images[&6].is_none(), "it is let go");
    wanted.merge(Wanted { open: Some((2, job("warlock"))), ..Default::default() });
    assert!(wanted.place.is_none() && wanted.images.is_empty());
}

/// A picture of the level stays its picture through its edited copies.
#[test]
fn an_edited_copy_is_the_same_level() {
    let mut view = LevelView::default();
    view.said.opened = Some((3, Ok(Opens { first: 4, last: 6 })));
    assert_eq!(view.opens(3), Some(Opens { first: 4, last: 6 }));
    assert_eq!(view.opens(2), None);
    view.said.status = Status { serial: 5, state: State::Ready, ..Default::default() };
    assert!(view.reading(3), "the newest copy is not read");
    view.said.status = Status { serial: 6, state: State::Ready, why: Some("no".into()), ..Default::default() };
    assert!(!view.reading(3));
    assert_eq!(view.edits_json(3), json!({"state": "failed", "why": "no"}));
    assert_eq!(view.failure(), None, "the picture before them stands");
}

/// The process draws for a reader alone. Studio is one until the whole level
/// is up, whatever the World shows, and with no window to show it for as
/// long as the level is open.
#[cfg(unix)]
#[test]
fn the_picture_is_read_until_the_whole_level_is_up_and_always_with_no_window() {
    use agent_proto::picture::{Opened, Ring, SlotMeta, Transport};
    let t = Temp::new("level-view-reads");
    let mut app = super::super::testing::editor(&t);
    let world = app.session.world_rev();
    let now = Instant::now();
    let path = t.0.join("picture");
    let ring = Ring::create(&path, (8, 8)).unwrap();
    let publish = |frame| {
        let meta = SlotMeta { camera: None, frame, tick: Some(1), present: frame, time_us: 0, width: 4, height: 2 };
        ring.publish(meta, &[0; 4 * 2 * 4]);
    };
    let opened = Opened {
        id: 1,
        transport: Transport::Ring,
        path: Some(path.clone()),
        size: [8, 8],
        format: "rgba8".into(),
        fps: 60,
    };
    let control = Arc::new(Control::default());
    let mut view = LevelView { enabled: true, ..Default::default() };
    view.process = Some(process(&t, &control, Picture::with_ring(Ring::open(&path).unwrap(), opened, now), now));
    let say = |reading| {
        *control.said() = Said {
            connected: true,
            opened: Some((world, Ok(Opens { first: 1, last: 1 }))),
            status: Status { serial: 1, state: State::Ready, reading, settled: false, ..Default::default() },
            ..Default::default()
        };
    };
    let mut step = |view: &mut LevelView| {
        view.step(&mut app, None, || None, now);
        view.picture().and_then(Picture::frame).map(|f| f.number)
    };

    say(true);
    assert_eq!(step(&mut view), None);
    assert!(view.coming(world) && view.catching_up(world));
    publish(1);
    assert_eq!(step(&mut view), Some(1), "a sketch");
    assert!(view.shows(world) && view.catching_up(world));
    assert!(view.sketch_ready(world) && !view.rests(world));
    assert_eq!((&view.json(world)["state"], &view.json(world)["reading"]), (&json!("ready"), &json!(true)));
    assert_eq!(view.edits_json(world)["state"], "shown", "nothing was edited");

    say(false);
    publish(2);
    assert_eq!(step(&mut view), Some(1), "from here on it is the World's to read");
    assert!(view.catching_up(world), "a capture waits for the last change");
    view.unwatched = true;
    assert_eq!(step(&mut view), Some(2));

    view.said.status.settled = true;
    view.said.status.present = 1;
    assert!(!view.settled_frame(world, 2), "the status still describes the old camera");
    view.said.status.present = 3;
    assert!(!view.settled_frame(world, 2), "the last draw has not arrived");
    view.said.status.present = 2;
    assert!(view.settled_frame(world, 2));
    assert!(view.ready_for_capture(world));
    view.expect_capture_draw();
    assert!(!view.ready_for_capture(world), "a new camera or look needs a new frame");
    publish(3);
    assert_eq!(step(&mut view), Some(3));
    view.said.status.settled = true;
    view.said.status.present = 3;
    assert!(view.ready_for_capture(world));
    view.said.opened = Some((world, Ok(Opens { first: 1, last: 2 })));
    view.said.status.serial = 2;
    assert!(view.shows(world), "the earlier copy can stay visible");
    assert!(!view.sketch_ready(world), "the previous copy is not the new sketch");
    assert!(!view.settled_frame(world, 2), "it cannot stand in for the edit");
}

#[test]
fn returning_to_the_sent_size_cancels_the_pending_resize() {
    let t = Temp::new("level-view-size");
    let mut app = super::super::testing::editor(&t);
    let world = app.session.world_rev();
    let now = Instant::now();
    let mut view = LevelView::default();
    view.sent.world = Some(world);
    view.sent.size = Some([640, 480]);
    view.tell(&mut app, world, Some([800, 480]), now);
    assert!(view.sizing.is_some());
    view.tell(&mut app, world, Some([640, 480]), now);
    assert!(view.sizing.is_none());
    assert_eq!(view.sent.size, Some([640, 480]));
}

/// A process that is not the renderer, with `picture` as its picture.
#[cfg(unix)]
pub(super) fn process(t: &Temp, control: &Arc<Control>, picture: Picture, now: Instant) -> Process {
    Process {
        child: std::process::Command::new("sleep").arg("60").spawn().unwrap().into(),
        socket: t.0.join("socket"),
        control: Arc::clone(control),
        picture: Some(picture),
        reopen: None,
        started: now,
        log: PathBuf::new(),
        files: tempfile::tempdir().unwrap(),
    }
}

/// The whole of the open level, on show from a process that is not the
/// renderer.
#[cfg(unix)]
pub(in crate::play) fn on_show(t: &Temp, app: &mut App, now: Instant) {
    let frame = crate::play::picture::Frame {
        camera: None,
        width: 4,
        height: 2,
        rgba: vec![40; 4 * 2 * 4],
        number: 1,
        tick: Some(1),
        present: 1,
        rev: 1,
        surface: None,
    };
    let control = Arc::new(Control::default());
    let world = app.session.world_rev();
    let mut view = LevelView { enabled: true, ..Default::default() };
    view.process = Some(process(t, &control, Picture::still(frame), now));
    *control.said() = Said {
        connected: true,
        opened: Some((world, Ok(Opens { first: 1, last: 1 }))),
        status: Status { serial: 1, state: State::Ready, settled: true, ..Default::default() },
        ..Default::default()
    };
    view.step(app, None, || None, now);
    app.pairing.level_view = view;
}

/// A window nobody sees tells the process, once, to let go of what it can.
#[cfg(unix)]
#[test]
fn a_hidden_window_spares_the_renderers_memory_once() {
    let t = Temp::new("level-view-hidden");
    let mut app = super::super::tests::editor(&t);
    let now = Instant::now();
    on_show(&t, &mut app, now);
    let mut view = std::mem::take(&mut app.pairing.level_view);
    // A machine short of memory has it told already.
    let short = view.sent.spare;
    view.seen(false, now);
    view.step(&mut app, None, || None, now + HIDDEN / 2);
    assert_eq!(view.sent.spare, short, "hidden for a moment");
    view.seen(false, now + HIDDEN);
    view.step(&mut app, None, || None, now + HIDDEN);
    assert!(view.sent.spare);
    view.seen(true, now + HIDDEN);
    assert_eq!(view.hidden, None);
    assert_eq!(view.pid(), view.process.as_ref().map(|p| p.child.id()));
}

#[test]
fn taking_empties_what_waits_and_ends_when_studio_is_done() {
    let control = Control::default();
    assert!(control.take(Duration::ZERO).is_some_and(|w| !w.any()), "nothing by the deadline");
    control.put(Wanted { size: Some([1, 1]), ..Default::default() });
    assert_eq!(control.take(Duration::from_secs(5)).and_then(|w| w.size), Some([1, 1]));
    assert!(control.take(Duration::ZERO).is_some_and(|w| !w.any()));
    control.put(Wanted { size: Some([2, 2]), ..Default::default() });
    control.close();
    assert!(control.take(Duration::from_secs(5)).is_none());
}

/// A level in Studio's memory reaches the process as a file of its own.
#[test]
fn bytes_in_memory_are_written_for_the_process() {
    let t = Temp::new("level-view-bytes");
    let held = Job { bytes: Some(Arc::from(&b"map bytes"[..])), ..job("lockout") };
    let params = held.ready(&t.0, 7).unwrap();
    assert_eq!(params.map, t.0.join("7.map"));
    assert_eq!(std::fs::read(&params.map).unwrap(), b"map bytes");
    assert_eq!(job("lockout").ready(&t.0, 8).unwrap().map, PathBuf::from("lockout.map"));
}

#[test]
fn the_program_beside_studio_comes_before_the_one_beside_h2() {
    let t = Temp::new("level-view-find");
    let name = format!("{}{}", ::level_view::BIN, std::env::consts::EXE_SUFFIX);
    let [studio, h2] = ["studio", "h2"].map(|dir| {
        let dir = t.0.join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    });
    let find = || find_beside(Some(&studio.join("h2studio")), Some(&h2.join("h2")));
    assert_eq!(find(), None);
    std::fs::write(h2.join(&name), "").unwrap();
    assert_eq!(find(), Some(h2.join(&name)));
    std::fs::write(studio.join(&name), "").unwrap();
    assert_eq!(find(), Some(studio.join(&name)));
}

#[cfg(unix)]
#[test]
fn a_long_folder_does_not_keep_the_renderer_from_starting() {
    let short = Path::new("/home/a/cache/level-view");
    assert_eq!(super::socket_path(short, "12-1.sock"), short.join("12-1.sock"));
    let long = PathBuf::from("/home").join("a".repeat(120));
    let path = super::socket_path(&long, "12-1.sock");
    assert!(path.as_os_str().len() <= super::SOCKET_MOST, "{path:?}");
    assert!(path.ends_with("level-view-12-1.sock"));
}

#[test]
fn a_missing_program_is_said_in_words_once() {
    let t = Temp::new("level-view-missing");
    let mut app = super::super::testing::editor(&t);
    let exe = t.0.join(format!("ick{}", std::env::consts::EXE_SUFFIX));
    let find = || find_beside(Some(&exe), None);
    let mut view = LevelView { enabled: true, ..Default::default() };
    let now = Instant::now();
    view.step(&mut app, None, find, now);
    assert_eq!(view.failure(), Some(missing().as_str()), "the World says it");
    assert_eq!(app.unseen_error(), Some(missing().as_str()), "and the footer");
    app.error_seen();
    view.restart();
    view.step(&mut app, None, find, now);
    assert_eq!(view.failure(), Some(missing().as_str()), "the World still says it");
    assert_eq!(app.unseen_error(), None, "the footer does not say it again");
}

#[test]
fn only_a_start_nobody_waits_for_is_quiet() {
    let quiet = Start { idle: true, drawn: true, asked: false, loaded: false, shown: false, warm: false };
    assert!(quiet.quiet());
    for loud in [
        Start { idle: false, ..quiet },
        Start { drawn: false, ..quiet },
        Start { asked: true, ..quiet },
        Start { loaded: true, ..quiet },
        Start { shown: true, ..quiet },
    ] {
        assert!(!loud.quiet(), "{loud:?}");
    }
    // One nobody needs yet stays quiet when it is up, until somebody does.
    let warm = Start { loaded: true, shown: true, warm: true, ..quiet };
    assert!(warm.quiet() && !(Start { asked: true, ..warm }).quiet());
}

/// Each game is lowered once at most: one that was raised stays raised.
#[test]
fn a_game_is_lowered_once_and_raised_once() {
    let mut priority = Priority::default();
    let mut calls = Vec::new();
    let mut keep = |game, quiet| priority.keep_with(game, quiet, |pid, low| {
        calls.push((pid, low));
        true
    });
    keep(None, true);
    keep(Some(7), true);
    keep(Some(7), true);
    keep(Some(7), false);
    keep(Some(7), true);
    keep(Some(8), true);
    keep(None, false);
    assert_eq!(calls, [(7, true), (7, false), (8, true)]);

    let mut refused = 0;
    let mut priority = Priority::default();
    for _ in 0..3 {
        priority.keep_with(Some(7), true, |_, _| {
            refused += 1;
            false
        });
    }
    assert_eq!(refused, 1, "a system that refuses is asked once");
}

/// A Play kept for the game starts it for this level alone, and is dropped
/// when its start fails, it is stopped or another level opens.
#[test]
fn a_waiting_play_is_of_its_level_and_ends_with_its_start() {
    let t = Temp::new("level-view-due");
    let mut app = super::super::testing::editor(&t);
    let mut play = Play::default();
    let now = Instant::now();
    let world = app.session.world_rev();
    app.pairing.set_game_start(GameStart::Play);
    app.pairing.requests.clear();
    assert!(!app.pairing.wants_game(world));

    play.play_when_ready(&mut app, Request::Play, false);
    assert!(app.pairing.wants_game(world), "the level's game is wanted from here on");
    play.drive_play_due(&mut app, now);
    assert_eq!(app.pairing.play_due, Some((world, Request::Play)), "no game yet: it waits");
    assert!(app.pairing.requests.is_empty());

    app.pairing.start_failure = Some("no h2".into());
    play.drive_play_due(&mut app, now);
    assert_eq!(app.pairing.play_due, None);

    app.pairing.start_failure = None;
    app.pairing.play_due = Some((world + 1, Request::Play));
    play.drive_play_due(&mut app, now);
    assert_eq!(app.pairing.play_due, None, "another level's");

    app.pairing.play_due = Some((world, Request::Play));
    app.pairing.set_game_start(GameStart::Never);
    play.drive_play_due(&mut app, now);
    assert_eq!(app.pairing.play_due, None);
}

/// With the game set never to start, Play says where that is changed; a
/// game already running is not in its way.
#[test]
fn never_refuses_what_starts_a_game() {
    let t = Temp::new("level-view-never");
    let mut app = super::super::testing::editor(&t);
    let play = Play::default();
    app.pairing.set_game_start(GameStart::Never);
    let mut link = play.link_view(&app);
    assert!(link.game_never && !link.play_waits);
    for request in [Request::Play, Request::WalkHere(None), Request::StartOwn, Request::StartAtRest, Request::Launch(None)] {
        assert_eq!(request.refusal(&link), Some(GAME_NEVER), "{request:?}");
    }
    assert_ne!(Request::Stop.refusal(&link), Some(GAME_NEVER));
    link.play_waits = true;
    assert_eq!(Request::Play.refusal(&link), None);

    app.pairing.set_game_start(GameStart::Play);
    assert!(!play.link_view(&app).game_never);
}

#[test]
fn another_start_or_an_end_replaces_a_waiting_play() {
    for request in [Request::Stop, Request::EndGame, Request::Launch(None), Request::StartOwn, Request::Play] {
        assert!(request.replaces_play(), "{request:?}");
    }
    for request in [Request::StartAtRest, Request::Pause, Request::Edit(true)] {
        assert!(!request.replaces_play(), "{request:?}");
    }
}

#[test]
fn a_level_view_that_is_off_says_so_and_shows_nothing() {
    let view = LevelView::default();
    assert!(!view.enabled, "tests start no process");
    assert!(!view.shows(0) && !view.coming(0));
    assert_eq!(view.json(0)["state"], "off");
}

/// The flocks' creatures go to the process when it lacks them, and no
/// oftener than it can lay them out.
#[test]
fn creatures_go_to_the_process_as_they_move() {
    use ::content::creatures_doc::Manner;
    use crate::app::{Action, CreatureAction};
    let t = Temp::new("level-view-life");
    let map = t.0.join("example.map");
    std::fs::write(&map, scenario_edit::fixture::fixture_with_spare(*b"crea")).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.edits_to_target();
    app.dispatch(Action::OpenSource(map));
    app.dispatch(Action::SetAllowGrowth(true));
    app.sync_tags();
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    app.creatures_go(at(0));
    assert_eq!(life(&app.creatures.life, None, at(0)), None, "a level with none is told of none");

    let area = scenario_edit::volumes::Frame { origin: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], size: [12.0, 12.0, 6.0] };
    app.creature_apply(CreatureAction::Hold { creature: None, manner: Manner::from_id("birds") }).unwrap();
    app.creature_apply(CreatureAction::Add { name: None, area }).unwrap();
    app.creatures_go(at(10));
    let first = life(&app.creatures.life, None, at(10)).unwrap();
    assert!(!first.is_empty() && first.iter().all(|p| p.index >= LIFE_FROM && p.marker().is_ok()));
    let sent = Some((app.creatures.life.serial(), at(10)));
    assert_eq!(life(&app.creatures.life, sent, at(900)), None, "they stand");

    app.creatures.on = true;
    app.creatures_go(at(910));
    app.creatures_go(at(960));
    assert_eq!(life(&app.creatures.life, sent, at(30)), None, "it was told a moment ago");
    assert_ne!(life(&app.creatures.life, sent, at(960)), Some(first));
}
