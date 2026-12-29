//! The page as it is used, headless, with devices that are nobody's. No job
//! is started, and no `xcrun`, `adb` or `git` is run. Each state is drawn at
//! both sizes it is judged at: `H2_STUDIO_SHOT_DIR` keeps the pictures.

use std::cell::RefCell;
use std::rc::Rc;

use dear_imgui_rs::Key;

use crate::app::device_hub::stand_in;
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App, Doc, shell_tests};
use crate::device_build::{State, Target};
use crate::devices::{Ask, Board, Code, Kind, Mend, Met, Need, Play, Reach, Trouble, View};
use crate::headless::Headless;
use crate::script::{Button, Step};
use crate::ui::kit::tokens::{size, space};

const DEVICES: Page = Page::Link(LinkPage::Devices);

/// The sizes of the window the page is judged at.
const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1000.0, 720.0]];

fn click(label: &str) -> Step {
    Step::Click(label.into(), Button::Left)
}

fn has(h: &Headless, label: &str) -> bool {
    h.scene.find(label).is_ok()
}

/// An app over an empty data folder.
fn bare(temp: &crate::app::map_cards_tests::Temp) -> App {
    let mut app = App::new();
    app.set_data_root(temp.0.join("data"));
    app
}

/// The page over an empty data folder.
fn page(h: &mut Headless, temp: &crate::app::map_cards_tests::Temp) -> App {
    let mut app = bare(temp);
    app.dispatch(Action::ShowHome);
    h.capture(&mut app, 3).unwrap();
    app
}

/// The page with `board`, at each of [`SIZES`]: `then` uses it, and what it
/// leaves is captured.
pub(super) fn state(name: &str, board: impl Fn() -> Board, then: impl Fn(&mut Headless, &mut App, &Rc<RefCell<Vec<Ask>>>)) {
    let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Ok(mut h) = Headless::new(size, 1.0) else { return };
        let t = crate::app::map_cards_tests::Temp::new(&format!("devices-{name}"));
        let mut app = bare(&t);
        let asked = stand_in::give(&mut app, board());
        super::open(&mut app);
        h.frames(&mut app, 4).unwrap();
        then(&mut h, &mut app, &asked);
        h.capture(&mut app, 3).unwrap();
        assert_eq!(app.device_build.state, State::Idle, "nothing is run by looking");
    }
}

/// The device of the stand-ins the page is on.
pub(super) fn on(app: &mut App, id: &str) {
    app.devices.picked = Some(id.to_owned());
}

/// The window of the devices at the left.
const LIST: &str = "##devices-list";

/// Presses the row of `id`, which a short window has under its fold.
fn pick(h: &mut Headless, app: &mut App, id: &str) {
    let row = format!("###device-{id}");
    h.into_sight(app, LIST, &row);
    h.step(app, &click(&row)).unwrap();
}

/// Scrolls the document until `label` is in it, and presses it.
pub(super) fn press(h: &mut Headless, app: &mut App, label: &str) {
    let own = h.scene.find("win:##device-setup").is_ok();
    let window = if (label.contains("device-need-") || label.contains("device-pair-")) && own {
        "win:##device-setup"
    } else if label.contains("device-item") || label.contains("device-remove") {
        "win:##device-contents"
    } else {
        "win:##device-front"
    };
    for _ in 0..40 {
        let ([_, top, _, foot], _) = h.scene.find(window).unwrap();
        let ([_, a, _, b], _) = h.scene.find(label).unwrap();
        if a >= top && b <= foot {
            return h.step(app, &click(label)).unwrap();
        }
        h.step(app, &Step::Move(window.into())).unwrap();
        h.step(app, &Step::Wheel(if a < top { 1.0 } else { -1.0 })).unwrap();
    }
    panic!("{label} never came into the page");
}

#[test]
fn a_device_at_rest_has_one_button_that_plays_there() {
    state("rest", stand_in::board, |h, app, asked| {
        for device in stand_in::devices() {
            assert!(has(h, &format!("{}###device-{}", device.name, device.id)), "{}", device.name);
        }
        assert!(has(h, "Play on Living Room###device-play"));
        assert!(has(h, "win:pane-devices-running"), "the right side is there with nothing running");
        assert!(has(h, "###device-item-m1"), "what is on it");
        h.capture(app, 2).unwrap();
        h.step(app, &click("Play on Living Room###device-play")).unwrap();
        assert!(asked.borrow().iter().any(|a| matches!(a, Ask::Play { device, play: Play::Game } if device == "tv")));
        h.frames(app, 2).unwrap();
        assert_eq!(app.devices.target_name(), Some("Living Room"), "Play goes there from now on");
    });
}

#[test]
fn a_run_on_its_way_is_a_line_of_stages_with_the_time_left() {
    let board = || Board { runs: vec![stand_in::run("tv")], ..stand_in::board() };
    state("run", board, |h, app, asked| {
        assert!(!has(h, "###device-play"), "one at a time");
        for stage in 0..6 {
            assert!(has(h, &format!("##device-stages-{stage}")));
        }
        assert!(has(h, "win:pane-devices-run-log"), "what the tools say is at the foot");
        h.capture(app, 1).unwrap();
        h.step(app, &click("###device-stop-run")).unwrap();
        assert_eq!(asked.borrow().last(), Some(&Ask::Stop { device: "tv".into() }));
        app.devices.board.runs = vec![stand_in::run("tv")];
    });
}

/// Playing on a device that is not linked links it: one press.
#[test]
fn an_unlinked_device_is_linked_and_played_on_in_one_press() {
    let board = || Board { unlinked: vec!["tv".into()], ..stand_in::board() };
    state("unlinked", board, |h, app, asked| {
        assert!(!has(h, "###device-mend"), "nothing is red before anything was tried");
        h.step(app, &click("Link and play on Living Room###device-play")).unwrap();
        let link = Ask::Link { device: "tv".into() };
        let at = |what: &dyn Fn(&Ask) -> bool| asked.borrow().iter().position(what);
        let (linked, played) = (at(&|a| *a == link), at(&|a| matches!(a, Ask::Play { device, .. } if device == "tv")));
        assert!(linked.is_some() && linked < played, "{:?}", asked.borrow());
    });
}

#[test]
fn a_run_that_stopped_says_what_to_do_with_the_button_that_does_it() {
    let board = || Board { runs: vec![stand_in::failed("tv", "Living Room")], ..stand_in::board() };
    state("failed", board, |h, app, asked| {
        assert!(has(h, "Try again###device-mend"));
        h.capture(app, 1).unwrap();
        press(h, app, "###device-mend");
        assert!(matches!(asked.borrow().last(), Some(Ask::Play { .. })), "{:?}", asked.borrow());
        app.devices.board.runs = vec![stand_in::failed("tv", "Living Room")];
        h.frames(app, 2).unwrap();
        press(h, app, "###device-said");
    });
}

#[test]
fn the_running_game_has_transport_above_the_log_and_contents_alongside() {
    let board = || Board { live: vec![stand_in::live("tv", stand_in::LIVE)], ..stand_in::board() };
    state("live", board, |h, app, asked| {
        assert!(has(h, "###status-device"), "the status bar says which game is edited");
        assert!(has(h, "##device-log-find"));
        assert!(has(h, "win:pane-devices-game-log"));
        assert!(has(h, "Play latest on Living Room###device-play"));
        assert!(has(h, "###device-item-m1"));
        // It scrolls with the files, under the last of them.
        let files = h.scene.items.iter().filter(|i| i.label.contains("###device-item-"));
        let end = files.map(|i| i.rect[3]).fold(f32::MIN, f32::max);
        let ([_, play, _, _], _) = h.scene.find("##device-contents>###device-play").unwrap();
        assert!(play >= end, "Next start stays below the files: {play}, and they end at {end}");
        h.capture(app, 2).unwrap();
        h.step(app, &click("##device-pause")).unwrap();
        assert_eq!(asked.borrow().last(), Some(&Ask::Pause { device: "tv".into() }));
        h.frames(app, 2).unwrap();
        assert!(app.devices.board.live("tv").unwrap().paused);
        assert!(has(h, "##device-step"));
        h.step(app, &click("##device-step")).unwrap();
        assert_eq!(asked.borrow().last(), Some(&Ask::Step { device: "tv".into() }));
        h.step(app, &click("###device-log-level-2")).unwrap();
    });
}

#[test]
fn details_replaces_the_picture_without_stopping_or_restarting_the_game() {
    let board = || Board { live: vec![stand_in::live("tv", stand_in::LIVE)], ..stand_in::board() };
    state("live-details", board, |h, app, asked| {
        h.step(app, &Step::Key(Key::D, 1)).unwrap();
        h.frames(app, 3).unwrap();
        assert!(app.devices.board.live("tv").is_some());
        assert!(has(h, "device-team") && has(h, "##device-log-find"));
        h.step(app, &Step::Key(Key::D, 1)).unwrap();
        h.frames(app, 3).unwrap();
        assert!(has(h, "##device-pause") && !has(h, "device-team"));
        assert!(!asked.borrow().iter().any(|a| matches!(a, Ask::Stop { .. } | Ask::Play { .. })));
    });
}

#[test]
fn performance_keeps_the_log_and_shows_when_the_game_has_ended() {
    let board = || Board { live: vec![stand_in::live("tv", stand_in::LIVE)], ..stand_in::board() };
    state("performance", board, |h, app, asked| {
        h.step(app, &click("###device-view-1")).unwrap();
        h.frames(app, 3).unwrap();
        assert_eq!(app.devices.performance.as_deref(), Some("tv"));
        assert!(has(h, "##device-frames") && has(h, "##device-memory") && has(h, "##device-log-find"));
        assert!(has(h, "##device-pause"));
        let live = app.devices.board.live.remove(0);
        app.devices.board.ended.push(live);
        h.frames(app, 3).unwrap();
        assert!(has(h, "##device-frames") && has(h, "##device-log-find"));
        assert!(!has(h, "##device-pause") && !has(h, "##device-stop-live"));
        let count = asked.borrow().len();
        h.step(app, &click("###device-view-0")).unwrap();
        h.frames(app, 3).unwrap();
        assert_eq!(asked.borrow().len(), count);
        assert!(has(h, "###device-play"));
    });
}

#[test]
fn a_device_that_sends_stills_or_no_picture_says_so() {
    for (name, view) in [("stills", View::Stills { age_s: 4.0 }), ("blind", View::None("An Xbox shows its picture on its own screen only".into()))] {
        let board = || {
            let mut live = stand_in::live("tv", view.clone());
            live.steps_off = Some("The game there can't be paused from here".into());
            live.debugger_off = Some("Xcode is not installed".into());
            Board { live: vec![live], ..stand_in::board() }
        };
        state(name, board, |h, app, asked| {
            let before = asked.borrow().len();
            h.step(app, &click("##device-pause")).unwrap();
            assert_eq!(asked.borrow().len(), before, "off, and it says why");
        });
    }
}

#[test]
fn a_crash_is_read_in_words_with_the_games_own_calls_bright() {
    state("crash", stand_in::board, |h, app, _| {
        h.step(app, &click("###device-see-crash")).unwrap();
        h.capture(app, 2).unwrap();
        h.step(app, &click("###device-crash-c1")).unwrap();
        h.frames(app, 2).unwrap();
        assert!(has(h, "###device-frame-2"));
    });
}

#[test]
fn a_save_that_is_only_there_is_asked_about_before_it_goes() {
    state("saves", stand_in::board, |h, app, asked| {
        for item in ["m1", "s1"] {
            press(h, app, &format!("###device-item-{item}"));
        }
        h.capture(app, 2).unwrap();
        press(h, app, "###device-remove");
        assert!(!asked.borrow().iter().any(|a| matches!(a, Ask::Remove { .. })), "asked first");
        h.frames(app, 2).unwrap();
        assert!(has(h, "###device-bring-first"));
    });
}

#[test]
fn details_has_what_is_sent_who_signs_and_the_commands() {
    for (id, there) in [("tv", "device-team"), ("quest", "device-discs"), ("xbox", "device-xbox-keys")] {
        state(&format!("details-{id}"), stand_in::board, |h, app, asked| {
            pick(h, app, id);
            h.step(app, &Step::Key(Key::D, 1)).unwrap();
            h.capture(app, 3).unwrap();
            assert!(has(h, "device-discs"), "the folder the discs are in");
            assert!(has(h, there), "{id}: {there}");
            assert!(!has(h, "###device-key-export") && !has(h, "###device-key-import"));
            assert!(!has(h, "###device-command-run"), "the commands are shut until they are asked for");
            press(h, app, "Build it all again###device-clean");
            assert_eq!(asked.borrow().last(), Some(&Ask::Clean { device: id.into() }));
            press(h, app, "###device-by-hand");
            h.frames(app, 3).unwrap();
            assert!(has(h, "###device-command-run"), "one list, one Run");
        });
    }
}

#[test]
fn a_set_up_goes_a_step_at_a_time_and_ticks_itself_off() {
    state("set-up", stand_in::board, |h, app, asked| {
        h.step(app, &click("###devices-add")).unwrap();
        h.capture(app, 2).unwrap();
        for kind in Kind::ALL {
            assert!(has(h, &format!("###device-kind-{}", kind.key())), "{kind:?}");
        }
        h.step(app, &click("###device-kind-quest")).unwrap();
        assert_eq!(asked.borrow().last(), Some(&Ask::SetUp { kind: Kind::Quest }));
        h.capture(app, 2).unwrap();
    });
}

/// The board with these devices as Apple TVs nobody paired.
fn unpaired(ids: &[&str]) -> Board {
    let mut board = stand_in::board();
    for device in board.devices.iter_mut().filter(|d| ids.contains(&d.id.as_str())) {
        (device.kind, device.reach) = (Kind::AppleTv, Reach::Untrusted);
    }
    board
}

#[test]
fn a_television_nobody_paired_is_asked_for_its_code_before_it_is_typed() {
    state("pair-tv", || unpaired(&["tv"]), |h, app, asked| {
        on(app, "tv");
        h.capture(app, 3).unwrap();
        press(h, app, "###device-pair");
        assert_eq!(asked.borrow().last(), Some(&Ask::Pair { device: "tv".into() }));
        h.capture(app, 3).unwrap();
        assert!(has(h, "##device-front>##device-need-typed"), "the television shows its code now");
        h.step(app, &click("##device-front>##device-need-typed")).unwrap();
        h.step(app, &Step::Type("123 456".into())).unwrap();
        h.capture(app, 1).unwrap();
        press(h, app, "##device-front>###device-need-act");
        assert_eq!(asked.borrow().last(), Some(&Ask::Code { code: Code::typed("123456").unwrap() }));
        h.frames(app, 3).unwrap();
        assert!(!has(h, "##device-need-typed"));
        assert_eq!(app.devices.board.set_up.as_ref().unwrap().next(), Some(Need::DeveloperMode), "it goes on by itself");
    });
}

#[test]
fn a_pairing_is_stopped_by_its_button_and_by_leaving_the_page() {
    state("pair-stop", || unpaired(&["tv"]), |h, app, asked| {
        on(app, "tv");
        h.frames(app, 3).unwrap();
        press(h, app, "###device-pair");
        h.frames(app, 3).unwrap();
        press(h, app, "##device-front>###device-pair-stop");
        assert_eq!(asked.borrow().last(), Some(&Ask::StopPair));
        h.capture(app, 3).unwrap();
        assert!(has(h, "##device-front>###device-need-act"), "another go");
        press(h, app, "##device-front>###device-need-act");
        h.frames(app, 3).unwrap();
        assert!(app.devices.board.set_up.as_ref().unwrap().pairs());
        let stops = || asked.borrow().iter().filter(|a| **a == Ask::StopPair).count();
        assert_eq!(stops(), 1);
        app.dispatch(Action::ShowHome);
        h.frames(app, 3).unwrap();
        assert_eq!(stops(), 2, "nobody is there to type it");
        super::open(app);
        h.frames(app, 3).unwrap();
    });
}

#[test]
fn several_televisions_are_picked_from_by_name() {
    let board = || {
        let mut setup = stand_in::set_up(Kind::AppleTv);
        setup.needs[1].1 = Met::Yes("Two of them".into());
        Board { set_up: Some(setup), ..unpaired(&["tv", "pad"]) }
    };
    state("pair-several", board, |h, app, asked| {
        app.devices.adds = true;
        h.capture(app, 3).unwrap();
        assert!(has(h, "###device-pair-tv") && !has(h, "###device-need-act"));
        press(h, app, "###device-pair-pad");
        assert_eq!(asked.borrow().last(), Some(&Ask::Pair { device: "pad".into() }));
    });
}

#[test]
fn a_television_that_is_not_seen_says_where_it_can_be() {
    let board = || {
        let mut setup = stand_in::set_up(Kind::AppleTv);
        setup.needs[1].1 = Met::No;
        Board { set_up: Some(setup), ..stand_in::board() }
    };
    state("pair-unseen", board, |h, app, asked| {
        app.devices.adds = true;
        h.capture(app, 3).unwrap();
        press(h, app, "Local Network settings…###device-need-act");
        assert!(asked.borrow().iter().any(|op| matches!(op, Ask::Need { kind: Kind::AppleTv, need: Need::Connect, .. })));
        press(h, app, "###device-pair-xcode");
        assert_eq!(asked.borrow().last(), Some(&Ask::PairInXcode));
    });
}

#[test]
fn game_access_waits_for_allow_after_signing() {
    let board = || {
        let mut setup = stand_in::set_up(Kind::Phone);
        for (_, met) in setup.needs.iter_mut().take_while(|(need, _)| *need != Need::Link) {
            *met = Met::Yes("Private information".into());
        }
        Board { set_up: Some(setup), ..stand_in::board() }
    };
    state("phone-link", board, |h, app, asked| {
        app.devices.adds = true;
        h.frames(app, 3).unwrap();
        assert!(has(h, "win:##setup-checks") && has(h, "##setup-event-0"));
        assert!(has(h, "win:##devices-connection"), "one phone matches the ongoing setup");
        assert!(!has(h, "##device-need-typed") && !has(h, "###device-need-said"));
        assert!(!asked.borrow().iter().any(|op| matches!(op, Ask::Need { need: Need::Link, .. })));
        assert_eq!(app.devices.board.set_up.as_ref().unwrap().next(), Some(Need::Link));
        press(h, app, "Allow###device-need-act");
        h.frames(app, 3).unwrap();
        assert!(asked.borrow().iter().any(|op| matches!(op, Ask::Need { need: Need::Link, .. })));
        assert_eq!(app.devices.board.set_up.as_ref().unwrap().next(), Some(Need::Disc));
        assert!(has(h, "Choose…###device-need-act"));
    });
}

#[test]
fn developer_mode_of_a_headset_shows_how_and_waits_to_be_told() {
    let board = || {
        let mut setup = stand_in::set_up(Kind::Quest);
        for (need, met) in &mut setup.needs {
            *met = if *need == Need::DeveloperMode { Met::Unseen } else { Met::Yes("Done".into()) };
        }
        Board { set_up: Some(setup), ..stand_in::board() }
    };
    state("quest-developer", board, |h, app, asked| {
        app.devices.adds = true;
        h.frames(app, 3).unwrap();
        assert!(has(h, "It is done###device-need-said"), "the page about it does not do it");
        press(h, app, "Show how…###device-need-act");
        assert!(asked.borrow().iter().any(|op| matches!(op, Ask::Need { kind: Kind::Quest, need: Need::DeveloperMode, .. })));
    });
}

#[test]
fn a_set_up_that_is_done_ends_by_itself_on_the_devices_page() {
    let board = || {
        let mut now = stand_in::set_up(Kind::Phone);
        now.needs.iter_mut().for_each(|(_, met)| *met = Met::Yes("Done".into()));
        now.device = Some("phone".into());
        Board { set_up: Some(now), ..stand_in::board() }
    };
    state("set-up-done", board, |h, app, asked| {
        assert!(asked.borrow().contains(&Ask::LeaveSetUp));
        assert!(app.devices.board.set_up.is_none());
        h.step(app, &click("Play on Sam's iPhone###device-play")).unwrap();
        assert!(asked.borrow().iter().any(|a| matches!(a, Ask::Play { device, .. } if device == "phone")));
    });
}

#[test]
fn no_devices_yet_shows_what_can_be_played_on() {
    state("none", || Board { looked: true, ..Board::default() }, |h, _, _| {
        assert!(has(h, "###device-kind-apple-tv"));
        assert!(has(h, "win:pane-devices-connect"));
        assert!(!has(h, "win:pane-devices-running"));
        assert!(has(h, "###devices-add"), "the Devices pane still offers setup");
    });
}

#[test]
fn setup_can_start_while_discovery_runs() {
    state("looking", || Board { looks: true, ..Board::default() }, |h, app, asked| {
        assert!(has(h, "win:pane-devices-connect"));
        assert!(has(h, "###devices-add"), "discovery does not hide setup");
        for kind in Kind::ALL {
            let ([_, top, _, bottom], _) = h.scene.find(&format!("###device-kind-{}", kind.key())).unwrap();
            let height = size::VALUE_ROW_INLINE + 2.0 * size::ROW + 2.0 * space::EDGE;
            assert_eq!(bottom - top, height, "{kind:?}");
        }
        h.step(app, &click("###device-kind-quest")).unwrap();
        assert_eq!(asked.borrow().last(), Some(&Ask::SetUp { kind: Kind::Quest }));
        h.frames(app, 3).unwrap();
        assert!(has(h, "win:##setup-checks"));
        assert!(!has(h, "win:pane-devices-connect"));
        app.devices.board.devices = stand_in::devices();
        h.frames(app, 3).unwrap();
        assert!(!has(h, "win:##devices-connection"), "two headsets, no confirmed device yet");
        assert!(has(h, "win:##setup-checks"), "discovery must not replace a setup in progress");
    });
}

#[test]
fn missing_tools_are_said_with_what_gets_them() {
    let board = || {
        let trouble = Trouble {
            what: "Xcode is not installed, so Apple's devices are not found".into(),
            todo: "Get it from the App Store, and open it once.".into(),
            mend: Some(Mend::SetUp(Kind::AppleTv, Need::Tools)),
            said: "xcrun: error: unable to find utility devicectl".into(),
        };
        let mut board = Board { blind: vec![(Kind::AppleTv, trouble)], ..stand_in::board() };
        board.devices.retain(|d| !d.kind.apple());
        board
    };
    state("no-tools", board, |h, app, asked| {
        h.capture(app, 1).unwrap();
        h.into_sight(app, LIST, "###device-blind-apple-tv");
        h.step(app, &click("###device-blind-apple-tv")).unwrap();
        assert_eq!(asked.borrow().last(), Some(&Ask::SetUp { kind: Kind::AppleTv }));
    });
}

#[test]
fn a_device_that_goes_in_the_middle_of_a_run_says_what_brings_it_back() {
    let board = || {
        let mut board = stand_in::board();
        board.devices[0].reach = Reach::Away(None);
        let mut run = stand_in::failed("tv", "Living Room");
        run.trouble = Some(Trouble {
            what: "Living Room went away while the maps were sent".into(),
            todo: "Turn it on and wait until it is on the network, then try again. What was sent is kept.".into(),
            mend: Some(Mend::Again),
            said: String::new(),
        });
        board.runs = vec![run];
        board
    };
    state("gone", board, |h, app, _| {
        on(app, "tv");
        h.frames(app, 2).unwrap();
        assert!(has(h, "###device-mend"));
        assert!(!has(h, "###device-said"), "no tool said anything");
    });
}

#[test]
fn two_games_run_at_once_and_each_has_its_own_page() {
    let board = || Board { live: vec![stand_in::live("phone", stand_in::LIVE)], runs: vec![stand_in::run("tv")], ..stand_in::board() };
    state("two", board, |h, app, _| {
        on(app, "tv");
        h.capture(app, 3).unwrap();
        assert!(has(h, "##device-stages-0") && !has(h, "##device-log-find"));
        h.step(app, &click("###device-phone")).unwrap();
        h.frames(app, 2).unwrap();
        assert!(!has(h, "##device-stages-0") && has(h, "##device-log-find"));
    });
}

/// An untrusted one, a locked one, one that is away and one that never can:
/// each says what it is, and the button does what comes next.
#[test]
fn a_device_that_is_not_ready_says_what_is_next() {
    let board = || {
        let mut board = stand_in::board();
        board.devices[1].reach = Reach::Untrusted;
        board.devices[2].never = Some("ick builds for this one on a Mac only".into());
        board
    };
    state("not-ready", board, |h, app, asked| {
        on(app, "phone");
        h.capture(app, 3).unwrap();
        h.step(app, &click("Set up Sam's iPhone###device-set-up")).unwrap();
        assert_eq!(asked.borrow().last(), Some(&Ask::SetUp { kind: Kind::Phone }));
        h.capture(app, 3).unwrap();
        assert!(has(h, "###device-phone") && !has(h, "win:##setup-checks"), "it is set up on its own page");
        assert!(has(h, "##device-front>###device-setup-leave"), "with its steps under its name");
        // What the phone asks is waited for; the next thing done here has its button.
        let set_up = app.devices.board.set_up.as_mut().unwrap();
        for (_, met) in set_up.needs.iter_mut().take_while(|(need, _)| *need != Need::Signing) {
            *met = Met::Yes("Done".into());
        }
        h.capture(app, 3).unwrap();
        assert!(has(h, "##device-front>###device-need-act"), "with what is next in it");
        app.devices.board.set_up = None;
        for id in ["pad", "xbox"] {
            pick(h, app, id);
            h.capture(app, 2).unwrap();
            let before = asked.borrow().len();
            h.step(app, &click("###device-play")).unwrap();
            assert!(asked.borrow().len() == before, "{id}: off, and it says why");
        }
    });
}

/// The keys: a number picks, P plays, S stops, K holds, D opens Details, A
/// adds.
#[test]
fn everything_is_done_with_the_keys_alone() {
    let board = || Board { live: vec![stand_in::live("phone", stand_in::LIVE)], ..stand_in::board() };
    state("keys", board, |h, app, asked| {
        h.step(app, &click("###device-tv")).unwrap();
        let mut key = |app: &mut App, key| {
            h.step(app, &Step::Key(key, 1)).unwrap();
            h.frames(app, 2).unwrap();
        };
        key(app, Key::Key2);
        assert_eq!(app.devices.picked.as_deref(), Some("phone"));
        key(app, Key::K);
        assert_eq!(asked.borrow().last(), Some(&Ask::Pause { device: "phone".into() }));
        key(app, Key::S);
        assert_eq!(asked.borrow().last(), Some(&Ask::Stop { device: "phone".into() }));
        key(app, Key::P);
        assert!(matches!(asked.borrow().last(), Some(Ask::Play { device, .. }) if device == "phone"));
        key(app, Key::A);
        assert!(has(h, "###device-kind-quest"));
    });
}

/// Behind Play in the toolbar: this computer, each device, and Play then
/// goes there.
#[test]
fn play_goes_to_the_device_picked_beside_it() {
    let board = || Board { live: vec![stand_in::live("quest", stand_in::LIVE)], ..stand_in::board() };
    state("picker", board, |h, app, asked| {
        app.dispatch(Action::ShowHome);
        h.frames(app, 3).unwrap();
        h.step(app, &click("##studio-bar>###bar-place")).unwrap();
        for id in ["tv", "phone", "quest", "xbox"] {
            assert!(has(h, &format!("###menu-play-on-{id}")), "{id}");
        }
        h.capture(app, 2).unwrap();
        h.step(app, &click("###menu-play-on-quest")).unwrap();
        h.frames(app, 3).unwrap();
        assert_eq!(app.devices.target_name(), Some("Quest 3"));
        h.step(app, &click("##studio-bar>###bar-play")).unwrap();
        h.frames(app, 3).unwrap();
        assert!(asked.borrow().iter().any(|a| matches!(a, Ask::Play { device, play: Play::Game } if device == "quest")));
        h.capture(app, 2).unwrap();
        app.play_on(None).unwrap();
    });
}

/// Devices is a page of the strip, one of it: the menu opens it over the
/// unsaved tag in front, which keeps its edits, and the tag's tab brings the
/// tag back as it was (docs/apps/studio/frame.md, "Pages and focus").
#[test]
fn the_page_leaves_the_unsaved_document_in_front_as_it_was() {
    let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1440.0, 960.0], 1.0) else {
        return;
    };
    let t = shell_tests::Temp::new("devices-dirty");
    let mut app = shell_tests::app(&t.0);
    let kit = Doc::Tag(shell_tests::kit_id());
    app.dispatch(Action::OpenDoc(kit));
    shell_tests::set(&mut app, shell_tests::kit_id(), "count", serde_json::json!(9));
    h.capture(&mut app, 3).unwrap();
    assert!(app.doc_dirty(kit));
    let before = (app.scope(), app.front_doc());
    assert!(!has(&h, "##document-tabs>###page-devices"));
    for _ in 0..2 {
        h.step(&mut app, &click("##menu-row>###menus-head-7")).unwrap();
        h.step(&mut app, &click("###menu-device-builds")).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), DEVICES);
        assert!(has(&h, "##document-tabs>###page-devices"));
        assert_eq!(app.frame_view()["body"], "page:devices");
        assert_eq!(app.front_doc(), Some(kit));
        assert!(app.doc_dirty(kit));
        assert_eq!(app.strip_pages().iter().filter(|p| **p == DEVICES).count(), 1);
    }

    app.dispatch(Action::FocusDoc(kit));
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.front_page(), Page::Doc(kit));
    assert_eq!((app.scope(), app.front_doc()), before);
    assert!(app.doc_dirty(kit));
    assert!(has(&h, "##document-tabs>###page-devices"), "Devices stays in the strip");

    app.open_page("devices").unwrap();
    app.close_link_page(LinkPage::Devices);
    assert_eq!(app.front_page(), Page::Doc(kit), "closed, the page under it shows again");
}

/// It opens with nothing open at all, and a device asked for from elsewhere
/// opens it once with that one picked.
#[test]
fn a_device_asked_for_opens_the_page_once_with_nothing_open() {
    let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1100.0, 920.0], 1.0) else {
        return;
    };
    let t = crate::app::map_cards_tests::Temp::new("devices-home");
    let mut app = page(&mut h, &t);
    assert!(app.tabs().is_empty());
    super::open(&mut app);
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.front_page(), DEVICES);
    assert_eq!(app.strip_pages(), [Page::Link(LinkPage::Home), DEVICES]);
    assert!(has(&h, "win:screen-devices"));
    app.close_link_page(LinkPage::Devices);
    assert!(app.home_front());

    app.device_build.open_target = Some(Target::Quest);
    h.capture(&mut app, 3).unwrap();
    assert_eq!(app.front_page(), DEVICES);
    assert!(app.device_build.open_target.is_none());
    assert!(has(&h, "###device-kind-quest"), "with no Quest yet, what can be added");
    assert_eq!(app.device_build.state, State::Idle);
    app.dispatch(Action::ShowHome);
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.front_page(), Page::Link(LinkPage::Home), "and it does not come back by itself");
}

/// The menu opens at the button, with the games and not the session's own
/// controls, which are the status bar's.
#[test]
fn choosing_a_game_opens_its_menu_beside_the_button() {
    let board = || Board { live: vec![stand_in::live("tv", stand_in::LIVE)], ..stand_in::board() };
    state("choose-game", board, |h, app, _| {
        let button = "Choose a game…###devices-choose-game";
        h.into_sight(app, LIST, button);
        let ([left, top, right, bottom], _) = h.scene.find(button).unwrap();
        h.step(app, &click(button)).unwrap();
        h.frames(app, 3).unwrap();
        assert!(has(h, "###menu-connection-lab"), "a game on another computer");
        assert!(has(h, "Living Room · Coagulation, Slayer###menu-connect-"), "the game on a device, by the device's name");
        assert!(!has(h, "###menu-session-director") && !has(h, "###menu-session-pause"), "the status bar's menu stays shut");
        let ([row, above, _, below], _) = h.scene.find("###menu-connection-lab").unwrap();
        assert!(row < right && row >= left - 24.0, "level with the button: {row} beside {left}..{right}");
        assert!(above >= bottom - 1.0 || below <= top + 1.0, "under the button or over it, never on it");
        h.capture(app, 1).unwrap();
        h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
        h.frames(app, 2).unwrap();
        assert!(!has(h, "###menu-connection-lab"));
    });
}

/// The row says why ick is not in the game there, and one press opens it.
#[test]
fn a_game_in_the_background_says_so_and_is_opened_there() {
    let board = || Board { joins: vec![("tv".into(), stand_in::behind("Living Room"))], ..stand_in::board() };
    state("background", board, |h, app, asked| {
        on(app, "tv");
        h.frames(app, 2).unwrap();
        assert!(has(h, "###device-play"), "it can be played on as before");
        h.capture(app, 2).unwrap();
        press(h, app, "###device-join-mend");
        assert_eq!(asked.borrow().last(), Some(&Ask::Open { device: "tv".into() }));
        app.poll_devices();
        h.frames(app, 2).unwrap();
        assert!(!has(h, "###device-join-mend"));
    });
}
