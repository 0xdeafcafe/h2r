//! A whole run on a device that is nobody's ([`crate::stand_in`]).

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use device_link::pairing::{Listens, new};
use device_link::wire::Wishes;
use serde_json::json;

use crate::board::{
    Ask, Beside, Board, Code, Joins, Kind, Live, Mend, Met, Need, Play, Reach, Sends, SetUp, Sort, Stage, Stands, Still, View,
};
use crate::build::Places;
use crate::build::tests::{device, places};
use crate::content::Hashes;
use crate::content::tests::{disc, noise};
use crate::kept::Memory;
use crate::machine::{Config, Machine};
use crate::run::{Front, Order, Progress, Reached, What, With, go};
use crate::stand_in::{Drives, StandIn};
use crate::temp::Temp;
use crate::tools::acted::{Acted, Turn};

struct Desk {
    temp: Temp,
    places: Places,
    memory: Memory,
    hashes: Hashes,
    device: Arc<StandIn>,
}

const ID: &str = "00008110-001";

fn desk(name: &str) -> Desk {
    let temp = Temp::new(name);
    let places = places(&temp);
    fs::create_dir_all(places.root.join("disc")).unwrap();
    fs::write(places.root.join("Cargo.toml"), b"[workspace]").unwrap();
    let big = noise(3_000_000);
    let files: &[(&str, &[u8])] = &[
        ("default.xbe", b"XBEH"),
        ("maps/mainmenu.map", b"menu"),
        ("maps/coagulation.map", &big),
        ("maps/zanzibar.map", b"other"),
    ];
    fs::write(places.root.join("disc/halo2.iso"), disc(files)).unwrap();
    let memory = Memory::open(&temp.0);
    let made = new("Desk", Listens::Inside).unwrap();
    memory.change(ID, |of| of.pairing = Some(made)).unwrap();
    Desk {
        hashes: Hashes::open(&places.work),
        device: StandIn::new(&temp),
        temp,
        places,
        memory,
    }
}

impl Desk {
    fn order(&self, what: What) -> Order {
        Order {
            device: device(Kind::Quest),
            sends: Sends::default(),
            what,
            clean: false,
        }
    }

    /// The open level, with `edit` in the middle of it.
    fn front(&self, edit: u8) -> What {
        let copy = self.temp.0.join("coagulation.map");
        let mut bytes = noise(3_000_000);
        bytes[1_500_000] = edit;
        fs::write(&copy, bytes).unwrap();
        What::Front(Front {
            words: "Coagulation".into(),
            level: "coagulation".into(),
            copy: Some(copy),
            ..Front::default()
        })
    }

    fn go(&self, order: &Order) -> (Progress, Result<Reached, Option<crate::board::Trouble>>) {
        let progress = Progress::new(order, &self.memory);
        let drives = Drives(Arc::clone(&self.device));
        let tools = Acted::default();
        let with = With {
            tools: &tools,
            driver: &drives,
            places: &self.places,
            hashes: &self.hashes,
            memory: &self.memory,
        };
        let done = go(&progress, order, &with);
        (progress, done)
    }

    /// What follows a game that runs.
    fn after(&self, order: &Order, reached: &Reached) -> Result<(), Option<crate::board::Trouble>> {
        let progress = Progress::new(order, &self.memory);
        let drives = Drives(Arc::clone(&self.device));
        let tools = Acted::default();
        let with = With {
            tools: &tools,
            driver: &drives,
            places: &self.places,
            hashes: &self.hashes,
            memory: &self.memory,
        };
        crate::run::after(&progress, order, &with, &reached.app)
    }

    fn count(&self) -> [usize; 3] {
        let c = &self.device.counts;
        [&c.builds, &c.installs, &c.starts].map(|n| n.load(Ordering::Relaxed))
    }

    fn there(&self, path: &str) -> PathBuf {
        self.device.path("c").join(path)
    }
}

#[test]
fn the_first_time_does_all_and_the_second_only_what_changed() {
    let desk = desk("run-twice");
    let (progress, done) = desk.go(&desk.order(desk.front(1)));
    let reached = done.expect("it plays");
    assert_eq!(reached.status.commit, "abc1234");
    let run = progress.run();
    assert!(
        run.steps
            .iter()
            .all(|s| matches!(s.stands, Stands::Done(_))),
        "{:?}",
        run.steps
    );
    assert_eq!(desk.count(), [1, 1, 1]);
    assert!(desk.there("disc/maps/coagulation.map").is_file());
    assert!(!desk.there("disc/maps/zanzibar.map").exists(), "later");
    assert!(desk.there("seed/analysis.h2a").is_file());
    let start = desk.device.started.lock().unwrap().clone().unwrap();
    assert_eq!(
        (start.level.as_deref(), start.play),
        (Some("coagulation"), true)
    );

    // The level is edited while the game runs: it opens the new one.
    let (progress, done) = desk.go(&desk.order(desk.front(2)));
    done.expect("it plays on");
    assert_eq!(
        desk.count(),
        [1, 1, 1],
        "no build, no install, no new start"
    );
    assert_eq!(desk.device.asked("map.reload"), 1);
    let steps = progress.run().steps;
    let of = |stage| steps.iter().find(|s| s.stage == stage).unwrap();
    assert_eq!(of(Stage::Build).stands, Stands::Done(None), "nothing to do");
    assert_eq!(of(Stage::Install).stands, Stands::Done(None));
    assert!(of(Stage::Install).last_s.is_some(), "the last time it had");

    // Another game type is no other level: the game starts anew with it.
    let What::Front(mut front) = desk.front(2) else {
        unreachable!()
    };
    front.variant = Some("[variant]".into());
    // What is left of the copy is done on the way, and its mark goes along.
    let mark = desk.temp.0.join("studio-package-map");
    let to = mark.clone();
    front.left = Some(crate::run::Left {
        words: "Putting Night into the level".into(),
        does: Arc::new(move || fs::write(&to, "coagulation").map_err(|e| e.to_string())),
        or: String::new(),
    });
    desk.go(&desk.order(What::Front(front)))
        .1
        .expect("it plays");
    assert_eq!(desk.count(), [1, 1, 2]);
    let start = desk.device.started.lock().unwrap().clone().unwrap();
    assert_eq!(start.variant.as_deref(), Some("[variant]"));
    let there = fs::read_to_string(desk.there("play/studio-package-map"));
    assert_eq!(there.unwrap(), "coagulation");
    fs::remove_file(mark).unwrap();

    // Nor are bots, and the app and its files stay.
    let What::Front(mut front) = desk.front(2) else {
        unreachable!()
    };
    let bots = crate::run::Bots {
        count: 3,
        difficulty: "mixed".into(),
    };
    front.bots = Some(bots.clone());
    front.mission = Some("map = \"coagulation\"".into());
    let order = desk.order(What::Front(front));
    desk.go(&order).1.expect("it plays");
    assert_eq!(desk.count(), [1, 1, 3]);
    let start = desk.device.started.lock().unwrap().clone().unwrap();
    assert_eq!(start.bots, Some(bots));
    assert_eq!(start.mission.as_deref(), Some("map = \"coagulation\""));
    desk.go(&order).1.expect("it plays on");
    assert_eq!(desk.count(), [1, 1, 3], "the same bots are no new start");

    // The sources changed: the app is new, and its files stay.
    desk.device.version.store(2, Ordering::Relaxed);
    desk.go(&desk.order(desk.front(2))).1.expect("it plays");
    assert_eq!(desk.count(), [2, 2, 4]);

    // The game itself brings the rest of the disc, while it runs.
    let order = desk.order(What::Game);
    let reached = desk.go(&order).1.expect("it plays");
    assert!(!desk.there("disc/maps/zanzibar.map").exists());
    assert!(
        desk.there("disc/maps/coagulation.map").is_file(),
        "what is there stays"
    );
    desk.after(&order, &reached).expect("it follows");
    assert!(desk.there("disc/maps/zanzibar.map").is_file());
    assert_eq!(desk.count(), [2, 2, 5]);
}

#[test]
fn a_copy_that_is_stopped_goes_on() {
    let desk = desk("run-stop");
    let order = desk.order(What::Game);
    let progress = Progress::new(&order, &desk.memory);
    progress.end();
    let drives = Drives(Arc::clone(&desk.device));
    let tools = Acted::default();
    let with = With {
        tools: &tools,
        driver: &drives,
        places: &desk.places,
        hashes: &desk.hashes,
        memory: &desk.memory,
    };
    assert_eq!(go(&progress, &order, &with).unwrap_err(), None);
    assert!(progress.run().stopping);
    assert_eq!(desk.count(), [0, 0, 0]);
    desk.go(&order).1.expect("the next one does all of it");
}

#[test]
fn a_connection_that_is_lost_is_made_again_and_the_copy_goes_on() {
    let desk = desk("run-cut");
    desk.device.cuts.store(2, Ordering::Relaxed);
    let (progress, done) = desk.go(&desk.order(desk.front(1)));
    done.expect("it plays all the same");
    assert_eq!(desk.device.cuts.load(Ordering::Relaxed), 0, "both were lost");
    assert_eq!(desk.count(), [1, 1, 1], "the app stayed open");
    assert_eq!(fs::metadata(desk.there("disc/maps/coagulation.map")).unwrap().len(), 3_000_000);
    assert!(progress.run().trouble.is_none());
}

#[test]
fn a_full_device_keeps_what_came_and_says_which_maps_it_has() {
    let desk = desk("run-full");
    let order = desk.order(What::Game);
    let reached = desk.go(&order).1.expect("it runs");
    let host = desk.device.host();
    // The menu is there; coagulation.map is three megabytes.
    host.takes_at_most(1 << 20);
    let trouble = desk.after(&order, &reached).unwrap_err().unwrap();
    assert!(
        trouble.what.contains("is full. It stopped at"),
        "{trouble:?}"
    );
    assert!(
        trouble.todo.starts_with("No map got there. "),
        "{trouble:?}"
    );
    assert_eq!(trouble.mend, Some(Mend::MakeRoom));
    assert!(!desk.there("disc/maps/coagulation.map").exists());
    let queue = host.following().queue;
    assert!(queue.full.is_some());
    assert_eq!(queue.ready(), 0);

    host.takes_at_most(u64::MAX);
    desk.after(&order, &reached).expect("somebody made room");
    assert!(desk.there("disc/maps/coagulation.map").is_file());
    assert_eq!(host.following().queue.full, None);
    assert_eq!(desk.count(), [1, 1, 1], "the game was left alone");
}

/// A disc whose first map is much, so that the ways to the device are tried.
fn much(desk: &Desk) -> Vec<u8> {
    let menu = noise(12 << 20);
    let files: &[(&str, &[u8])] = &[("default.xbe", b"XBEH"), ("maps/mainmenu.map", &menu)];
    fs::write(desk.places.root.join("disc/halo2.iso"), disc(files)).unwrap();
    menu
}

#[test]
fn the_quicker_way_to_the_device_takes_the_files() {
    let desk = desk("run-routes");
    let menu = much(&desk);
    // 6 MB a second.
    desk.device.tunnel.store(60_000, Ordering::Relaxed);
    let (progress, done) = desk.go(&desk.order(What::Game));
    done.expect("it plays");
    assert_eq!(
        fs::read(desk.there("disc/maps/mainmenu.map")).unwrap(),
        menu
    );
    let tunnelled = desk.device.tunnelled.load(Ordering::Relaxed);
    assert!(
        (1 << 20..6 << 20).contains(&tunnelled),
        "a little to try it, and no more: {tunnelled}"
    );
    let route = progress.route().expect("both were tried");
    assert!(route.contains("Apple's developer tunnel took"), "{route}");
    assert!(route.ends_with("The files go over the network"), "{route}");
    let log = &progress.run().log;
    assert!(log.iter().any(|l| **l == *route));
    assert!(
        log.iter().any(|l| l.contains("B/s over the network")),
        "{log:?}"
    );
}

#[test]
fn the_tunnel_takes_them_where_nothing_else_gets_there() {
    let desk = desk("run-walled");
    let menu = much(&desk);
    desk.device.tunnel.store(400_000, Ordering::Relaxed);
    desk.device.walled.store(true, Ordering::Relaxed);
    let (progress, done) = desk.go(&desk.order(What::Game));
    done.expect("it plays");
    assert_eq!(
        fs::read(desk.there("disc/maps/mainmenu.map")).unwrap(),
        menu
    );
    assert_eq!(progress.route(), None, "there was one way");
    assert!(desk.device.tunnelled.load(Ordering::Relaxed) > 12 << 20);
}

#[test]
fn an_install_that_loses_the_device_is_done_again() {
    let desk = desk("run-drop");
    desk.device.drops.store(1, Ordering::Relaxed);
    let (progress, done) = desk.go(&desk.order(What::Game));
    done.expect("it plays all the same");
    assert_eq!(desk.count(), [1, 1, 1], "nothing was built twice");
    assert!(progress.run().trouble.is_none());
}

#[test]
fn the_game_plays_once_halo_2_is_there_and_the_rest_follows() {
    let desk = desk("run-after");
    // The Map Pack, as it was made of its disc before.
    let iso = desk.places.root.join("disc/mappack.iso");
    fs::write(&iso, b"a disc").unwrap();
    let pack = desk.places.work.join("seed/pack");
    let offer = "disk/Partition1/TDATA/4D530064/$c/offer";
    fs::create_dir_all(pack.join(offer)).unwrap();
    fs::write(pack.join(offer).join("a.map"), b"a level").unwrap();
    let made = json!({ "of": { "pack": crate::build::image(&iso).unwrap() }, "whole": true });
    fs::write(pack.join("made.json"), made.to_string()).unwrap();

    let order = desk.order(What::Game);
    let reached = desk.go(&order).1.expect("it plays");
    assert_eq!(reached.after, ["the rest of Halo 2", "the Map Pack"]);
    let (level, start) = (
        desk.there("disc/maps/coagulation.map"),
        desk.there("disc/maps/mainmenu.map"),
    );
    assert!(
        start.is_file() && !level.exists(),
        "the game did not wait for a level"
    );
    let following = desk.device.host().following();
    assert_eq!(following.queue.left, ["coagulation", "zanzibar"]);
    assert_eq!(
        (
            following.queue.ready(),
            following.queue.levels.len(),
            following.comes
        ),
        (0, 2, false)
    );
    assert!(desk.device.started.lock().unwrap().is_some());
    assert!(desk.there("seed/analysis.h2a").is_file());
    let there = desk.there("seed/h2data").join(offer).join("a.map");
    assert!(!there.exists(), "the game did not wait for it");

    desk.device.cuts.store(1, Ordering::Relaxed);
    desk.after(&order, &reached).expect("it follows");
    assert_eq!(fs::metadata(level).unwrap().len(), 3_000_000);
    let following = desk.device.host().following();
    assert!(following.queue.left.is_empty() && following.comes);
    assert_eq!(fs::read(&there).unwrap(), b"a level");
    assert!(desk.there("seed/analysis.h2a").is_file());
    assert_eq!(desk.count(), [1, 1, 1], "the game was left alone");

    let again = desk.go(&order).1.expect("it plays again");
    assert!(again.after.is_empty(), "nothing is missing now");
    assert!(there.is_file());
}

#[test]
fn nothing_goes_while_a_match_is_played_and_a_picked_map_goes_first() {
    let desk = desk("run-picked");
    let order = desk.order(What::Game);
    let reached = desk.go(&order).1.expect("it runs");
    let host = desk.device.host();
    let plays = |plays, picked: &[&str]| {
        host.wishes(Wishes {
            plays,
            picked: picked.iter().map(|p| (*p).to_owned()).collect(),
        });
    };
    let maps = ["coagulation", "zanzibar"].map(|m| desk.there(&format!("disc/maps/{m}.map")));
    plays(true, &[]);
    std::thread::scope(|scope| {
        let sends = scope.spawn(|| desk.after(&order, &reached));
        std::thread::sleep(Duration::from_millis(1500));
        assert!(maps.iter().all(|m| !m.exists()), "a match is played");
        assert!(host.following().comes, "and the game knows that they come");
        plays(false, &["zanzibar"]);
        sends.join().unwrap().expect("it goes on");
    });
    let [other, picked] = maps.map(|m| fs::metadata(m).unwrap().modified().unwrap());
    assert!(picked <= other, "the picked one was first");
}

#[test]
fn another_disc_takes_the_place_of_the_last_one_before_the_game_runs() {
    let desk = desk("run-other");
    let order = desk.order(What::Game);
    let reached = desk.go(&order).1.expect("it runs");
    desk.after(&order, &reached).expect("it follows");
    let files: &[(&str, &[u8])] = &[
        ("default.xbe", b"XBEH"),
        ("maps/mainmenu.map", b"menu"),
        ("maps/zanzibar.map", b"OTHER"),
    ];
    fs::write(desk.places.root.join("disc/halo2.iso"), disc(files)).unwrap();
    let reached = desk.go(&order).1.expect("it runs");
    assert!(!desk.there("disc/maps/coagulation.map").exists());
    assert!(
        !desk.there("disc/maps/zanzibar.map").exists(),
        "it is another one"
    );
    desk.after(&order, &reached).expect("it follows");
    assert_eq!(
        fs::read(desk.there("disc/maps/zanzibar.map")).unwrap(),
        b"OTHER"
    );
}

#[test]
fn what_is_wrong_is_said_in_a_sentence_with_what_mends_it() {
    let desk = desk("run-wrong");
    desk.device.locked.store(true, Ordering::Relaxed);
    let (progress, done) = desk.go(&desk.order(What::Game));
    let trouble = done.unwrap_err().unwrap();
    assert_eq!(
        trouble.mend,
        Some(Mend::SetUp(Kind::Quest, Need::UsbDebugging))
    );
    let run = progress.run();
    assert_eq!(run.at().unwrap().stage, Stage::Check);
    assert_eq!(run.trouble, Some(trouble));

    desk.device.locked.store(false, Ordering::Relaxed);
    desk.device.ends.store(true, Ordering::Relaxed);
    let (progress, done) = desk.go(&desk.order(What::Game));
    let trouble = done.unwrap_err().unwrap();
    assert!(trouble.what.contains("ended while it started"));
    assert_eq!(trouble.mend, Some(Mend::Again), "what is there is kept");
    assert_eq!(trouble.said, "no picture");
    assert_eq!(progress.run().at().unwrap().stage, Stage::Start);

    desk.memory.change(ID, |of| of.pairing = None).unwrap();
    let trouble = desk.go(&desk.order(What::Game)).1.unwrap_err().unwrap();
    assert_eq!(trouble.mend, Some(Mend::Link));

    fs::remove_file(desk.places.root.join("disc/halo2.iso")).unwrap();
    let made = new("Desk", Listens::Inside).unwrap();
    desk.memory
        .change(ID, |of| of.pairing = Some(made))
        .unwrap();
    let trouble = desk.go(&desk.order(What::Game)).1.unwrap_err().unwrap();
    assert_eq!(trouble.mend, Some(Mend::ChooseDisc));
}

/// Asks `machine` again and again until `is` holds of the board.
fn until(machine: &mut Machine, board: &mut Board, what: &str, is: impl Fn(&Board) -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        machine.poll(board, &|_| Sends::default());
        if is(board) {
            return;
        }
        assert!(Instant::now() < end, "never {what}: {:?}", board.runs);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// One test at a time has [`DEVICE`].
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
// The machine makes its drivers from a function, which holds nothing.
static DEVICE: std::sync::Mutex<Option<Arc<StandIn>>> = std::sync::Mutex::new(None);

fn drivers(_: Kind) -> Option<Box<dyn crate::driver::Driver>> {
    let device = DEVICE.lock().unwrap().clone().unwrap();
    Some(Box::new(Drives(device)))
}

#[test]
fn only_the_latest_ended_game_survives_and_it_cannot_be_controlled() {
    let mut board = Board::default();
    for title in ["first", "second"] {
        board.live.push(Live {
            device: ID.into(),
            plays: title.into(),
            edits: true,
            ..Live::default()
        });
        board.finish_live(ID);
        assert!(board.live(ID).is_none());
        assert_eq!(board.ended.len(), 1);
        assert_eq!(board.ended[0].plays, title);
        assert!(!board.ended[0].edits);
    }
}

#[test]
fn the_board_follows_a_game_from_play_to_stop() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let desk = desk("m");
    *DEVICE.lock().unwrap() = Some(Arc::clone(&desk.device));
    let sends = |_: Kind| Sends::default();
    let tools = Acted::default()
        .says("devices -l", format!("List\n{ID} device usb:1\n"))
        .says("shell getprop", "Quest 3\n14\nLoft\n")
        .fails("devicectl", "no");
    let config = Config {
        places: desk.places.clone(),
        home: desk.temp.0.clone(),
        agents: desk.temp.0.join("a"),
        tools: Arc::new(tools),
        drivers,
        wake: Arc::new(|| {}),
    };
    let mut machine = Machine::new(config);
    let mut board = Board::default();
    machine.ask(&Ask::Look, None, &sends).unwrap();
    until(&mut machine, &mut board, "looked", |b| b.looked);
    assert_eq!(board.devices[0].name, "Loft");

    let play = Ask::Play {
        device: ID.into(),
        play: Play::Front,
    };
    assert!(machine.ask(&play, None, &sends).is_err(), "nothing is open");
    let front = desk.front(1);
    machine.ask(&play, Some(front.clone()), &sends).unwrap();
    assert!(machine.ask(&play, Some(front), &sends).is_err(), "once");
    until(&mut machine, &mut board, "live", |b| b.live(ID).is_some());
    assert!(board.run(ID).is_none(), "the run is over");
    until(&mut machine, &mut board, "seen", |b| {
        let live = b.live(ID).unwrap();
        !live.log.is_empty() && !live.frame_ms.is_empty()
    });
    let view = &board.live(ID).unwrap().view;
    assert_eq!((view, desk.device.asked("next")), (&View::Waits, 0));

    // Its picture comes while somebody looks, and no longer.
    machine.pictures(Some(ID));
    until(&mut machine, &mut board, "pictures", |b| {
        let live = b.live(ID).unwrap();
        live.shot.serial > 1 && matches!(live.view, View::Live { .. })
    });
    machine.pictures(Some("another"));
    until(&mut machine, &mut board, "a still", |b| {
        matches!(b.live(ID).unwrap().view, View::Stills { .. })
    });
    let came = board.live(ID).unwrap().shot.serial;
    assert!(came <= desk.device.asked("next") as u64, "one for each ask");
    // One as large as the game draws comes when it is asked for.
    assert_eq!(desk.device.asked("host.screenshot"), 0);
    let whole = Ask::Picture { device: ID.into() };
    machine.ask(&whole, None, &sends).unwrap();
    until(&mut machine, &mut board, "a whole one", |b| {
        b.live(ID).unwrap().still != Still::Unasked
    });
    let live = board.live(ID).unwrap();
    assert_eq!((live.frame_ms[0], live.memory_most), (20.0, Some(200.0)));
    assert!(live.samples.iter().any(|s| s.frame_ms == Some(20.0) && s.at_s <= live.for_s));
    assert_eq!(live.shot.size, [2, 1]);
    assert!(live.shot.rgba[0].abs_diff(200) < 9);
    let Still::Here(whole) = &live.still else {
        panic!("{:?}", live.still)
    };
    assert_eq!((whole.size, whole.rgba[0]), ([1, 1], 9));
    assert!(live.log.iter().any(|l| l.words == "Coagulation is ready"));

    // Its agent API is a socket here.
    let socket = machine.socket(ID).unwrap();
    let mut client = agent_proto::Client::connect(&socket).unwrap();
    let said = client
        .call("session.status", serde_json::json!({}))
        .unwrap();
    assert_eq!(said["at"]["map"], "coagulation");

    machine
        .ask(&Ask::Pause { device: ID.into() }, None, &sends)
        .unwrap();
    until(&mut machine, &mut board, "paused", |b| {
        b.live(ID).is_some_and(|l| l.paused)
    });
    assert_eq!(desk.device.asked("session.claim"), 1);

    // A package of the person's goes to the game that runs.
    let package = desk.places.data.join("packages/night");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("a.toml"), b"a").unwrap();
    machine
        .ask(&Ask::Read { device: ID.into() }, None, &sends)
        .unwrap();
    until(&mut machine, &mut board, "read", |b| {
        b.store(ID).is_some_and(|s| !s.reads && !s.items.is_empty())
    });
    let item = &board.store(ID).unwrap().items[0];
    assert_eq!((item.sort, item.beside), (Sort::Package, Beside::Here));
    let send = Ask::Send {
        device: ID.into(),
        items: vec![item.id.clone()],
    };
    machine.ask(&send, None, &sends).unwrap();
    until(&mut machine, &mut board, "sent", |b| {
        b.store(ID).unwrap().items[0].beside == Beside::Same
    });
    assert!(desk.device.path("data/packages/night/a.toml").is_file());

    // What is forgotten stops listening too.
    drop(client);
    machine
        .ask(&Ask::Forget { device: ID.into() }, None, &sends)
        .unwrap();
    until(&mut machine, &mut board, "let go of", |b| b.live.is_empty());
    assert!(board.ended.is_empty(), "forgetting discards historical readings too");
    assert!(desk.memory_of_file().is_none(), "its pairing is gone here");
    let end = Instant::now() + Duration::from_secs(20);
    while desk.device.path("private/pair.json").exists() {
        assert!(Instant::now() < end, "and there");
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Desk {
    /// The pairing as another start of ick reads it.
    fn memory_of_file(&self) -> Option<device_link::pairing::Kept> {
        Memory::open(&self.temp.0).of(ID).pairing
    }
}

/// A game somebody else started is there from the moment ick is: nothing is
/// built, sent or started for it, and one that can't be reached says why.
#[test]
fn a_game_that_runs_already_is_connected_to_whoever_started_it() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let desk = desk("joins");
    *DEVICE.lock().unwrap() = Some(Arc::clone(&desk.device));
    desk.go(&desk.order(desk.front(1))).1.expect("it plays");
    let seen = |of: &mut crate::kept::Of| {
        of.seen.kind = Kind::Quest.key().into();
        of.seen.name = "Loft".into();
    };
    desk.memory.change(ID, seen).unwrap();
    let sends = |_: Kind| Sends::default();
    let start = |name: &str| {
        let tools = Acted::default()
            .says("devices -l", format!("List\n{ID} device usb:1\n"))
            .says("shell getprop", "Quest 3\n14\nLoft\n")
            .fails("devicectl", "no");
        let mut machine = Machine::new(Config {
            places: desk.places.clone(),
            home: desk.temp.0.clone(),
            agents: desk.temp.0.join(name),
            tools: Arc::new(tools),
            drivers,
            wake: Arc::new(|| {}),
        });
        machine.joins();
        (machine, Board::default())
    };
    let set = |flag: &std::sync::atomic::AtomicBool, on| flag.store(on, Ordering::Relaxed);

    let (mut machine, mut board) = start("a");
    until(&mut machine, &mut board, "live", |b| b.live(ID).is_some());
    assert!(!board.looked, "no list was asked for");
    assert_eq!((board.devices[0].name.as_str(), board.devices[0].reach), ("Loft", Reach::Usb));
    assert_eq!(board.live(ID).unwrap().plays, "Coagulation");
    assert_eq!(board.live(ID).unwrap().socket, machine.socket(ID));
    assert!(board.joins.is_empty() && board.runs.is_empty());
    let open = Ask::Open { device: ID.into() };
    assert!(machine.ask(&open, None, &sends).is_err(), "it is connected");
    drop(machine);

    // Behind another app its port is shut, and a press brings it back.
    set(&desk.device.behind, true);
    let (mut machine, mut board) = start("b");
    until(&mut machine, &mut board, "behind", |b| matches!(b.joins(ID), Some(Joins::Behind(_))));
    let mend = board.joins(ID).and_then(Joins::trouble).unwrap().mend.clone();
    assert_eq!(mend, Some(Mend::Open));
    assert!(board.live.is_empty());
    machine.ask(&open, None, &sends).unwrap();
    until(&mut machine, &mut board, "live again", |b| b.live(ID).is_some());
    assert!(board.joins.is_empty());
    drop(machine);

    // One that is off is asked again at once when somebody looks again.
    set(&desk.device.away, true);
    let (mut machine, mut board) = start("c");
    until(&mut machine, &mut board, "away", |b| matches!(b.joins(ID), Some(Joins::Away(_))));
    set(&desk.device.away, false);
    machine.ask(&Ask::Look, None, &sends).unwrap();
    until(&mut machine, &mut board, "back", |b| b.live(ID).is_some());
    assert_eq!(desk.count(), [1, 1, 1], "nothing was built, sent or started");

    // Without the pairing a person made there is nothing to connect with.
    drop(machine);
    desk.memory.change(ID, |of| of.pairing = None).unwrap();
    let (mut machine, mut board) = start("d");
    machine.ask(&Ask::Look, None, &sends).unwrap();
    until(&mut machine, &mut board, "looked", |b| b.looked && !b.looks && b.joins.is_empty());
    assert!(board.live.is_empty());
}

/// A Mac whose tools list one Apple TV that no computer paired, and have it
/// paired once `turns` went well.
fn pairs_a_tv(name: &str, turns: Vec<Turn>) -> (Desk, Machine, Arc<Acted>) {
    let desk = desk(name);
    *DEVICE.lock().unwrap() = Some(Arc::clone(&desk.device));
    let pairs = !turns.iter().any(|t| matches!(t, Turn::Hangs | Turn::Fails(_)));
    let asked = Arc::new(AtomicBool::new(false));
    let was = Arc::clone(&asked);
    let tools = Acted::default()
        .says("xcode-select", "/Xcode")
        .does(move |call| {
            call.words().contains("list devices").then(|| {
                // The list before the television was asked, and the one after.
                let paired = was.load(Ordering::Relaxed) && pairs;
                let tv = json!({
                    "identifier": if paired { "NEW-1" } else { "OFFER-1" },
                    "deviceProperties": { "name": "Loft" },
                    "hardwareProperties": { "platform": "tvOS", "deviceType": "appleTV" },
                    "connectionProperties": { "pairingState": if paired { "paired" } else { "unpaired" } },
                });
                let list = json!({ "result": { "devices": [tv] } });
                fs::write(call.args.last().unwrap(), list.to_string()).unwrap();
                Ok(Vec::new())
            })
        })
        .when_talked(asked)
        .talks(turns)
        .fails("devices -l", "no");
    let tools = Arc::new(tools);
    let config = Config {
        places: desk.places.clone(),
        home: desk.temp.0.clone(),
        agents: desk.temp.0.join("a"),
        tools: tools.clone(),
        drivers,
        wake: Arc::new(|| {}),
    };
    (desk, Machine::new(config), tools)
}

fn asks(board: &Board) -> bool {
    let met = board.set_up.as_ref().and_then(|s| s.met(Need::PairCode));
    matches!(met, Some(Met::Asks(_)))
}

fn trouble(board: &Board) -> Option<&str> {
    board.set_up.as_ref()?.trouble.as_ref().map(|t| t.what.as_str())
}

#[test]
fn a_television_nobody_paired_is_paired_and_the_set_up_goes_on() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let turns = vec![Turn::Says("Enter pairing PIN:"), Turn::Hears("123456\n")];
    let (_desk, mut machine, tools) = pairs_a_tv("pair-m", turns);
    let sends = |_: Kind| Sends::default();
    let mut board = Board::default();
    let code = Ask::Code { code: Code::typed("123456").unwrap() };
    machine.ask(&Ask::SetUp { kind: Kind::AppleTv }, None, &sends).unwrap();
    until(&mut machine, &mut board, "found", |b| {
        !b.devices.is_empty() && b.set_up.as_ref().and_then(SetUp::next) == Some(Need::PairCode)
    });
    assert_eq!((board.devices[0].name.as_str(), board.devices[0].reach), ("Loft", Reach::Untrusted));
    assert!(machine.ask(&code, None, &sends).is_err(), "nothing asked for it");

    let pair = Ask::Pair { device: board.devices[0].id.clone() };
    machine.ask(&pair, None, &sends).unwrap();
    machine.poll(&mut board, &sends);
    assert!(board.set_up.as_ref().unwrap().pairs(), "it says so at once");
    assert!(machine.ask(&pair, None, &sends).is_err(), "once");
    until(&mut machine, &mut board, "asked", asks);
    // A look on the way takes nothing back.
    machine.ask(&Ask::Look, None, &sends).unwrap();
    until(&mut machine, &mut board, "looked", |b| b.looked && !b.looks);
    assert!(asks(&board));

    machine.ask(&code, None, &sends).unwrap();
    assert!(machine.ask(&code, None, &sends).is_err(), "one answer for one question");
    until(&mut machine, &mut board, "paired", |b| {
        b.set_up.as_ref().is_some_and(|s| matches!(s.met(Need::PairCode), Some(Met::Yes(_)))) && b.devices[0].id == "NEW-1"
    });
    let up = board.set_up.as_ref().unwrap();
    assert_eq!((up.next(), up.about.as_deref()), (Some(Need::DeveloperMode), Some("NEW-1")));
    assert!(up.trouble.is_none() && board.devices.len() == 1, "{:?}", board.devices);
    assert_eq!(tools.asked("manage pair --device OFFER-1"), 1);
    assert!(machine.ask(&Ask::StopPair, None, &sends).is_err(), "it is over");
}

#[test]
fn a_pairing_is_ended_by_the_person_by_leaving_and_with_the_window() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let hangs = || vec![Turn::Says("Enter pairing PIN:"), Turn::Hangs];
    let sends = |_: Kind| Sends::default();
    for way in ["stop", "leave", "close"] {
        let (_desk, mut machine, tools) = pairs_a_tv(&format!("pair-{way}"), hangs());
        let mut board = Board::default();
        machine.ask(&Ask::SetUp { kind: Kind::AppleTv }, None, &sends).unwrap();
        until(&mut machine, &mut board, "found", |b| !b.devices.is_empty());
        // The same as the button of the step, with one television here.
        let need = Ask::Need { kind: Kind::AppleTv, need: Need::PairCode, typed: String::new() };
        machine.ask(&need, None, &sends).unwrap();
        until(&mut machine, &mut board, "asked", asks);
        assert_eq!(tools.talking(), 1);
        match way {
            "stop" => {
                machine.ask(&Ask::StopPair, None, &sends).unwrap();
                until(&mut machine, &mut board, "stopped", |b| trouble(b).is_some());
                assert_eq!(trouble(&board), Some("Pairing with Loft was stopped"));
                assert_eq!(board.set_up.as_ref().unwrap().next(), Some(Need::PairCode), "another go");
            }
            "leave" => {
                machine.ask(&Ask::LeaveSetUp, None, &sends).unwrap();
                machine.poll(&mut board, &sends);
                assert!(board.set_up.is_none());
            }
            _ => drop(machine),
        }
        assert_eq!(tools.talking(), 0, "{way}");
    }
}
