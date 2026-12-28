//! The app's side of a device's game, with no device: what is asked of the
//! connection to a game, and what is refused before anything is written.
use std::sync::atomic::AtomicUsize;

use device_play::build::Places;
use device_play::tools::Real;

use super::*;
use crate::app::device_hub::stand_in;
use crate::play::testing::Temp;

fn there(socket: Option<&str>) -> Vec<(String, Option<PathBuf>)> {
    vec![("tv".to_owned(), socket.map(PathBuf::from))]
}

fn with(socket: &str) -> Now {
    Now { with: Some(socket.into()), ..Now::default() }
}

#[test]
fn a_level_that_was_played_there_takes_the_edits_made_here() {
    let mut edits = Edits { wants: Some(Want::of("tv")), with: None };
    let free = Now::default();
    assert_eq!(edits.next(&free, &[], |_| true), None, "it is on its way");
    assert_eq!(edits.next(&free, &there(Some("/a/tv")), |_| false), Some(Request::PairSocket(Endpoint::Unix("/a/tv".into()))));
    assert_eq!(edits.next(&free, &there(Some("/a/tv")), |_| false), None, "asked once");
    let there = there(Some("/a/tv"));
    assert_eq!(edits.next(&with("/a/tv"), &there, |_| false), None, "it loads");
    let ready = Now { takes: true, ..with("/a/tv") };
    assert_eq!(edits.next(&ready, &there, |_| false), Some(Request::Edit(true)));
    let on = Now { edits: true, ..ready };
    assert_eq!(edits.next(&on, &there, |_| false), None);
    assert!(edits.wants.is_none());

    // The game there ends: this app lets go of it, once.
    assert_eq!(edits.next(&on, &[], |_| false), Some(Request::Unpair));
    assert_eq!(edits.next(&on, &[], |_| false), None);
}

#[test]
fn a_game_that_is_here_already_is_not_left() {
    for now in [with("/a/own"), Now { busy: true, ..Now::default() }] {
        let mut edits = Edits { wants: Some(Want::of("tv")), with: None };
        assert_eq!(edits.next(&now, &there(Some("/a/tv")), |_| false), None);
        assert!(edits.wants.is_none(), "nor later");
        assert_eq!(edits.next(&now, &[], |_| false), None);
    }
    // A run that failed leaves nothing to connect to.
    let mut edits = Edits { wants: Some(Want::of("tv")), with: None };
    assert_eq!(edits.next(&Now::default(), &[], |_| false), None);
    assert!(edits.wants.is_none());
}

fn reaches(temp: &Temp) -> Reaches {
    let at = |name: &str| temp.0.join(name);
    let config = Config {
        places: Places { root: at("root"), work: at("work"), data: at("data") },
        home: at("home"),
        agents: at("agents"),
        tools: Arc::new(Real::default()),
        drivers: |_| None,
        wake: Arc::new(|| {}),
    };
    Reaches::with(config)
}

#[test]
fn what_can_not_be_played_there_is_refused_at_once() {
    let temp = Temp::new("device-machine");
    let mut app = App::new();
    app.devices.board = stand_in::board();
    let xbox = app.devices.board.devices.iter().find(|d| d.kind == Kind::Xbox).unwrap().id.clone();
    let tv = app.devices.board.devices.iter().find(|d| d.kind != Kind::Xbox).unwrap().id.clone();
    let mut reaches = reaches(&temp);
    let mut play = |device: &str, play| reaches.ask(&mut app, &Ask::Play { device: device.to_owned(), play }).unwrap_err();
    assert_eq!(play(&tv, Play::Front), "Open a level first");
    assert!(play(&xbox, Play::Front).contains("Play the game itself"));
    assert!(play(&tv, Play::Tag(1)).contains("not connected"));
    assert!(play(&tv, Play::Game).contains("not listed"), "the machinery has not found it");
}

#[test]
fn a_run_keeps_the_window_drawing_until_it_is_over() {
    let woken = Arc::new(AtomicUsize::new(0));
    let of = Arc::clone(&woken);
    let pulse = Pulse::new(Arc::new(move || {
        of.fetch_add(1, Ordering::Relaxed);
    }))
    .unwrap();
    pulse.beats(true);
    let end = Instant::now() + Duration::from_secs(20);
    while woken.load(Ordering::Relaxed) < 2 {
        assert!(Instant::now() < end, "it never woke the window twice");
        thread::sleep(Duration::from_millis(10));
    }
    pulse.beats(false);
    thread::sleep(2 * BEAT);
    let rests = woken.load(Ordering::Relaxed);
    thread::sleep(2 * BEAT);
    assert_eq!(woken.load(Ordering::Relaxed), rests);
}

/// A walk waits for the level to get to the device and for somebody to be in
/// it there, and is let go when the run ends without a game.
#[test]
fn a_walk_on_a_device_waits_for_the_level_to_run_there() {
    use crate::app::device_hub::stand_in;
    let mut app = App::new();
    let socket = PathBuf::from("/tmp/tv.sock");
    let there = [("tv".to_owned(), Some(socket.clone()))];
    let now = Now { with: Some(socket), busy: false, takes: true, edits: true };
    let asked = Walk { device: "tv".into(), at: [1.0, 2.0, 3.0], begun: false, since: Instant::now() };

    let nothing = Board::default();
    assert_eq!(walked(&mut app, &nothing, &now, &there, asked.clone()), Some(asked.clone()), "it was only just asked for");
    let coming = Board { runs: vec![stand_in::run("tv")], ..Board::default() };
    let begun = walked(&mut app, &coming, &now, &there, asked).unwrap();
    assert!(begun.begun);
    assert_eq!(walked(&mut app, &nothing, &now, &there, begun.clone()), None, "it was stopped on its way");
    let runs = Board { live: vec![stand_in::live("tv", stand_in::LIVE)], ..Board::default() };
    assert_eq!(walked(&mut app, &runs, &now, &there, begun.clone()), Some(begun), "nobody is in the level yet");
    assert!(app.pairing.requests.is_empty());
}
