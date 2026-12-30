//! Devices that are nobody's, in every state the page can show, for the
//! headless tests and captures. The machine here does what is asked at once
//! and keeps what it was asked.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::Machine;
use crate::app::App;
use crate::devices::{
    Ask, Beside, Board, Crash, Device, Frame, Holds, Item, Joins, Kind, Level, Line, Live, Mend, Met, Need, Reach, Run, Sample, SetUp, Shot, Sort, Stage, Stands, Step, Still, Store, Trouble, View,
};

fn ago(s: u64) -> Option<SystemTime> {
    SystemTime::now().checked_sub(Duration::from_secs(s))
}

fn device(id: &str, name: &str, kind: Kind, [model, code, os]: [&str; 3], reach: Reach, holds: Holds) -> Device {
    Device { id: id.into(), name: name.into(), kind, model: model.into(), code: code.into(), os: os.into(), reach, holds, never: None }
}

fn game(current: bool) -> Holds {
    Holds::Game { commit: Some("1a2b3c4".into()), at: ago(7200), current }
}

/// Six devices, one in each way of being here or not.
pub(crate) fn devices() -> Vec<Device> {
    vec![
        device("tv", "Living Room", Kind::AppleTv, ["Apple TV 4K", "AppleTV14,1", "tvOS 27.1"], Reach::Network, game(false)),
        device("phone", "Sam's iPhone", Kind::Phone, ["iPhone 18 Pro", "iPhone18,1", "iOS 27.1"], Reach::Usb, game(true)),
        device("pad", "Kitchen iPad", Kind::Tablet, ["iPad Pro", "iPad16,3", "iPadOS 27.0"], Reach::Locked, Holds::Nothing),
        device("quest", "Quest 3", Kind::Quest, ["Quest 3", "Quest 3", "Horizon OS 91"], Reach::Usb, game(true)),
        device("quest-2", "Loft headset", Kind::Quest, ["Quest 3S", "Quest 3S", "Horizon OS 91"], Reach::Asleep, Holds::Unknown),
        device("xbox", "Den Xbox", Kind::Xbox, ["Xbox Series S", "Xbox Series S", ""], Reach::Away(ago(200_000)), game(false)),
    ]
}

fn step(stage: Stage, stands: Stands, now: &str, last_s: f32) -> Step {
    Step { stage, stands, now: now.into(), last_s: Some(last_s) }
}

/// The game on its way, with its maps going over.
pub(crate) fn run(device: &str) -> Run {
    Run {
        device: device.into(),
        plays: "Coagulation, Slayer".into(),
        steps: vec![
            step(Stage::Check, Stands::Done(Some(2.0)), "", 2.0),
            step(Stage::Build, Stands::Done(Some(48.0)), "", 71.0),
            step(Stage::Install, Stands::Done(Some(31.0)), "", 34.0),
            step(Stage::Content, Stands::Now { since_s: 21.0, share: Some(0.3) }, "Coagulation, 54 of 180 MB", 66.0),
            step(Stage::Start, Stands::Waits, "", 4.0),
            step(Stage::Connect, Stands::Waits, "", 6.0),
        ],
        trouble: None,
        stopping: false,
        log: Arc::new(["   Compiling h2host v0.1.0", "    Finished `release` profile in 47.82s", "Installing on the device", "Sending coagulation.map, 180 MB"].map(Arc::from).to_vec()),
    }
}

/// It stopped at Install: the device was locked.
pub(crate) fn failed(device: &str, name: &str) -> Run {
    let mut run = run(device);
    run.steps[2].stands = Stands::Failed;
    run.steps[3].stands = Stands::Waits;
    run.steps[3].now.clear();
    run.trouble = Some(Trouble {
        what: format!("{name} is locked, so the game could not be put on it"),
        todo: "Unlock it and keep it awake, then try again. What was built is kept.".into(),
        mend: Some(Mend::Again),
        said: "ERROR: The device is locked. (com.apple.dt.CoreDeviceError error 10004)".into(),
    });
    run
}

/// Its game is open behind another app, where it can't be reached.
pub(crate) fn behind(name: &str) -> Joins {
    Joins::Behind(Trouble {
        what: format!("The game on {name} is not on its screen"),
        todo: "Its system lets a game answer only while it is in front. Open it on the device, or from here".into(),
        mend: Some(Mend::Open),
        said: "Connection refused (os error 61)".into(),
    })
}

/// Stripes and a sky, so a picture is seen to be one: nothing of a game.
fn shot() -> Shot {
    let [w, h] = [320u32, 180u32];
    let rgba = (0..w * h).flat_map(|n| {
        let (x, y) = (n % w, n / w);
        let ground = y > 110 + (x / 40) % 3 * 6;
        let [r, g, b] = if ground { [70 + (x / 16 % 2) as u8 * 14, 104, 58] } else { [60, 110 + (y / 3) as u8, 190] };
        [r, g, b, 255]
    });
    Shot { size: [w, h], rgba: Arc::new(rgba.collect()), serial: 1 }
}

/// Small pictures as the game draws them.
pub(crate) const LIVE: View = View::Live { per_s: 14.6, held: false };

/// The game that runs, for four minutes.
pub(crate) fn live(device: &str, view: View) -> Live {
    let says = [
        (Level::Info, "boot", "Coagulation is ready in 6.1 s"),
        (Level::Info, "net", "Listening for ick"),
        (Level::Debug, "render", "412 draws, 1.9 M triangles"),
        (Level::Warning, "audio", "A sound had no room and was left out"),
        (Level::Info, "game", "Slayer, first to 50"),
        (Level::Debug, "render", "418 draws, 1.9 M triangles"),
        (Level::Error, "assets", "forest_ground_bump does not read, so a plain one is shown"),
        (Level::Info, "net", "ick is editing this game"),
    ];
    let log = (0..64).map(|n| {
        let (level, from, words) = says[n % says.len()];
        Line { at_s: n as f32 * 3.7, level, from: from.into(), words: words.into() }
    });
    let frame_ms: Vec<_> = (0..120).map(|n| if n % 37 == 30 { 27.0 } else { 14.6 + (n % 5) as f32 * 0.4 }).collect();
    let memory_mb: Vec<_> = (0..120).map(|n| 1310.0 + (n as f32 * 0.21).sin() * 24.0 + n as f32 * 0.8).collect();
    let samples = frame_ms.iter().zip(&memory_mb).enumerate().map(|(n, (&ms, &mb))| {
        Sample { at_s: 126.0 + n as f32, frame_ms: Some(ms), memory_mb: Some(mb) }
    }).collect();
    Live {
        device: device.into(),
        plays: "Coagulation, Slayer".into(),
        socket: Some(format!("/nobody/agents/device-{device}.sock").into()),
        for_s: 246.0,
        shot: if matches!(view, View::Stills { .. } | View::Live { .. }) { shot() } else { Shot::default() },
        view,
        still: Still::Unasked,
        paused: false,
        edits: true,
        log: log.collect(),
        first: 0,
        frame_ms,
        memory_mb,
        samples,
        memory_most: Some(2850.0),
        follows: None,
        stopped: None,
        steps_off: None,
        debugger_off: None,
    }
}

pub(crate) fn crashes() -> Vec<Crash> {
    let frame = |name: &str, place: &str, ours| Frame { name: name.into(), place: place.into(), ours };
    vec![
        Crash {
            id: "c2".into(),
            at: ago(5400),
            what: "The game used more memory than the device gives it".into(),
            said: "Jetsam, per-process limit".into(),
            commit: Some("1a2b3c4".into()),
            frames: Vec::new(),
            unnamed: None,
        },
        Crash {
            id: "c1".into(),
            at: ago(90_000),
            what: "A part of the game read past the end of a list".into(),
            said: "SIGABRT, panicked at index 12 of 12".into(),
            commit: Some("0f9e8d7".into()),
            frames: vec![
                frame("abort", "libsystem_c.dylib", false),
                frame("core::panicking::panic_bounds_check", "", false),
                frame("level_objects::pick::nearest", "crates/extensions/level-objects/src/pick.rs:88", true),
                frame("h2host::frame::tick", "crates/apps/h2host/src/frame.rs:214", true),
                frame("start", "dyld", false),
            ],
            unnamed: None,
        },
    ]
}

pub(crate) fn store() -> Store {
    let item = |id: &str, sort, name: &str, mb: u64, beside| Item {
        id: id.into(),
        sort,
        name: name.into(),
        bytes: mb * 1_048_576,
        at: ago(86_400),
        beside,
        moves: false,
        off: None,
    };
    Store {
        items: vec![
            item("m1", Sort::Map, "Coagulation", 180, Beside::Behind),
            item("m2", Sort::Map, "Ivory Tower", 142, Beside::Same),
            item("m3", Sort::Map, "Spillway", 96, Beside::Here),
            item("p1", Sort::Package, "Night on Coagulation", 12, Beside::Same),
            item("p2", Sort::Package, "Old rockets", 3, Beside::There),
            item("s1", Sort::Save, "Campaign, Outskirts", 1, Beside::There),
            item("s2", Sort::Save, "Profile Sam", 1, Beside::Ahead),
        ],
        free: Some(41 * 1_073_741_824),
        whole: Some(128 * 1_073_741_824),
        reads: false,
        trouble: None,
    }
}

/// Half way through an Apple TV's set-up.
pub(crate) fn set_up(kind: Kind) -> SetUp {
    let needs = Need::of(kind).iter().enumerate().map(|(n, need)| {
        let met = match (n, need) {
            (0, Need::Tools) if kind.apple() => Met::Yes("Xcode 27.1".into()),
            (0, Need::Tools) => Met::Yes("Android tools 37".into()),
            (0, _) => Met::Unseen,
            (1, Need::Connect) => Met::Yes("Seen on this network".into()),
            _ => Met::No,
        };
        (*need, met)
    });
    SetUp { kind, needs: needs.collect(), about: None, device: None, trouble: None }
}

fn pairs(up: &mut SetUp, stands: Met) {
    for (_, met) in up.needs.iter_mut().filter(|(need, _)| *need == Need::PairCode) {
        met.clone_from(&stands);
    }
}

/// The board of someone with six devices, none of which does anything.
pub(crate) fn board() -> Board {
    Board {
        devices: devices(),
        looked: true,
        crashes: vec![("tv".into(), crashes())],
        stores: vec![("tv".into(), store()), ("phone".into(), store())],
        ..Board::default()
    }
}

/// Does what is asked in the next frame, and keeps what that was.
#[derive(Default)]
pub(crate) struct Pretend {
    asked: Rc<RefCell<Vec<Ask>>>,
    new: Vec<Ask>,
}

impl Machine for Pretend {
    fn ask(&mut self, _app: &mut App, ask: &Ask) -> Result<(), String> {
        self.asked.borrow_mut().push(ask.clone());
        self.new.push(ask.clone());
        Ok(())
    }

    fn poll(&mut self, _app: &mut App, board: &mut Board) {
        for ask in self.new.drain(..) {
            match ask {
                Ask::Play { device, .. } => {
                    board.runs.retain(|r| r.device != device);
                    board.runs.push(run(&device));
                }
                Ask::Stop { device } => {
                    board.runs.retain(|r| r.device != device);
                    board.finish_live(&device);
                }
                Ask::Pause { device } | Ask::Resume { device } => {
                    for live in board.live.iter_mut().filter(|l| l.device == device) {
                        live.paused = !live.paused;
                    }
                }
                Ask::Picture { device } => {
                    for live in board.live.iter_mut().filter(|l| l.device == device) {
                        live.still = Still::Here(shot());
                    }
                }
                Ask::Remove { device, items } => {
                    for (_, store) in board.stores.iter_mut().filter(|(d, _)| *d == device) {
                        store.items.retain(|i| !items.contains(&i.id));
                    }
                }
                Ask::Send { device, items } => {
                    for (_, store) in board.stores.iter_mut().filter(|(d, _)| *d == device) {
                        store.items.iter_mut().filter(|i| items.contains(&i.id)).for_each(|i| i.beside = Beside::Same);
                    }
                }
                Ask::SetUp { kind } => board.set_up = Some(set_up(kind)),
                Ask::Said { need, .. } | Ask::Need { need, .. } => {
                    for (of, met) in board.set_up.iter_mut().flat_map(|s| &mut s.needs) {
                        if *of == need {
                            *met = Met::Yes("Done".into());
                        }
                    }
                }
                Ask::Pair { device } => {
                    let up = board.set_up.get_or_insert_with(|| set_up(Kind::AppleTv));
                    up.about = Some(device);
                    pairs(up, Met::Asks("Living Room shows a code".into()));
                }
                Ask::Code { .. } => board.set_up.iter_mut().for_each(|up| pairs(up, Met::Yes("It trusts this computer".into()))),
                Ask::StopPair => {
                    for up in &mut board.set_up {
                        pairs(up, Met::No);
                        up.trouble = Some(Trouble {
                            what: "Pairing with Living Room was stopped".into(),
                            todo: "It is not paired. Pair… asks it for a new code".into(),
                            mend: None,
                            said: String::new(),
                        });
                    }
                }
                Ask::LeaveSetUp => board.set_up = None,
                Ask::Forget { device } => {
                    board.devices.retain(|d| d.id != device);
                    board.live.retain(|l| l.device != device);
                    board.ended.retain(|l| l.device != device);
                    board.timings.remove(&device);
                }
                Ask::Link { device } => board.unlinked.retain(|id| *id != device),
                Ask::Open { device } => board.joins.retain(|(of, _)| *of != device),
                Ask::Mended { device } => board.runs.retain(|r| r.device != device || !r.failed()),
                Ask::Look | Ask::PairInXcode | Ask::Step { .. } | Ask::Debugger { .. } | Ask::Read { .. } | Ask::Bring { .. } | Ask::Clean { .. } => {}
            }
        }
    }
}

/// Gives `app` these devices, and answers what is asked of them.
pub(crate) fn give(app: &mut App, board: Board) -> Rc<RefCell<Vec<Ask>>> {
    let machine = Pretend::default();
    let asked = machine.asked.clone();
    app.devices.set_machine(Box::new(machine));
    app.devices.board = board;
    asked
}
