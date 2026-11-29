use super::*;
use crate::level_boot::{MODE_CAMPAIGN, MODE_MAINMENU, MODE_MULTIPLAYER, OPT_PATH, OPT_PATH_LEN};
use crate::theater::actions::at_update;
use crate::theater::game_start::tests::{Temp, block, game};
use crate::theater::tests::{arena, host_facts, options};
use agent::sim::calls::Call;
use film::file::FilmActions;
use runtime::guest::Permissions;
use serde_json::json;
use settings::Value as Setting;
use std::sync::Arc;

/// Where the synthetic engine builds its update, and the machine's state.
const UPDATE: u32 = 0xc2_0000;
const STATE: u32 = 0x80_0000;
const ACTION: usize = 0x5c;
const SETTING: &str = "coop.join_in_progress";

const FIRST: &str = "scenarios\\solo\\03a_oldmombasa\\03a_oldmombasa";
const SECOND: &str = "scenarios\\multi\\zanzibar\\zanzibar";

/// An options block that names its scenario, as `level_boot::Request::recorded`
/// reads one.
fn named(mode: u32, salt: u8, scenario: &str) -> Vec<u8> {
    let mut options = block(mode, salt);
    let at = OPT_PATH as usize;
    options[at..at + OPT_PATH_LEN as usize].fill(0);
    options[at..at + scenario.len()].copy_from_slice(scenario.as_bytes());
    options
}

fn machine(options: &[u8], words: [u32; 2]) -> runtime::Guest {
    let mut g = game(options, words);
    g.map_zeroed(UPDATE, 0x5000, Permissions::RW).unwrap();
    g
}

/// The engine builds the tick's update: one player, an action of its own.
fn engine_update(g: &mut runtime::Guest, n: u64) {
    let mut action = [0x11u8; ACTION];
    action[0] = n as u8;
    g.set_u32(UPDATE + 8, 1).unwrap();
    g.write_bytes(UPDATE + 12, &action, 1).unwrap();
}

/// The synthetic game: its state is a function of every update it has taken.
fn step(g: &mut runtime::Guest) {
    let mask = g.u32(UPDATE + 8).unwrap();
    let first = g.u8(UPDATE + 12).unwrap();
    let state = g.u32(STATE).unwrap();
    g.set_u32(
        STATE,
        state
            .wrapping_mul(31)
            .wrapping_add(u32::from(first))
            .wrapping_add(mask * 7)
            .wrapping_add(1),
    )
    .unwrap();
}

/// A tick of a game, as the engine runs it: the update is built, the hook
/// sees it, the game takes it, the tick ends. False once the session
/// stopped counting.
fn tick(session: &Arc<Session>, g: &mut runtime::Guest, n: u64) -> bool {
    {
        let state = session.lock();
        if state.complete || state.failure.is_some() {
            return false;
        }
    }
    engine_update(g, n);
    {
        let state = session.lock();
        at_update(session, state, g, Ok(UPDATE));
    }
    step(g);
    session.checkpoint(g);
    true
}

/// A default recording into the library `dir`.
fn recorder_of(dir: &Temp, xbe: &[u8]) -> Arc<Session> {
    let facts = Facts { light: false, player_features: true, ..host_facts() };
    let session = Session::open(Some(dir.0.clone()), None, facts, xbe, &options(&dir.0))
        .unwrap()
        .unwrap();
    let store = Arc::new(settings::Store::defaults(&[&crate::setting_defs::COOP_JOIN_IN_PROGRESS]));
    assert!(session.video_menu.set(store).is_ok());
    session
}

fn store(session: &Session) -> Arc<settings::Store> {
    session.video_menu.get().unwrap().clone()
}

/// The ticks of the film being recorded; `None` outside a game.
fn film_ticks(session: &Session) -> Option<u64> {
    let s = session.lock();
    let Mode::Record(r) = &s.mode else { panic!("a recording") };
    r.game.as_ref().map(|game| game.film.ticks())
}

/// Play one game of `ticks` ticks into the recorder and end it, so its
/// film is sealed. Returns the film tick of its first update.
fn record_game(rec: &Arc<Session>, options: &[u8], words: [u32; 2], ticks: u64) -> u64 {
    let mut g = machine(options, words);
    rec.game_activated(&g);
    let first = film_ticks(rec).expect("the game's film opens at its activation") + 1;
    {
        let mut s = rec.lock();
        let Mode::Record(r) = &mut s.mode else { panic!("a recording") };
        r.meta.start_for_test(first, "zanzibar", film::blam::Mode::Custom);
    }
    for n in 1..=ticks {
        assert!(tick(rec, &mut g, n));
    }
    {
        let mut s = rec.lock();
        let Mode::Record(r) = &mut s.mode else { panic!("a recording") };
        r.meta.start_for_test(first, "zanzibar", film::blam::Mode::Custom);
        r.match_over = true;
    }
    rec.finish(false).unwrap();
    first
}

/// The films sealed so far, by path.
fn cuts(rec: &Session) -> Vec<PathBuf> {
    let s = rec.lock();
    let mut films = s.outcome.films.clone();
    films.sort();
    films
}

struct Viewer {
    dir: Temp,
    rec: Arc<Session>,
    film: PathBuf,
    options: Vec<u8>,
    queue: calls::Shared,
    returned: Arc<Mutex<Vec<String>>>,
    /// Why each returned film stopped, beside `returned`.
    why: Arc<Mutex<Vec<Option<String>>>>,
    first: u64,
}

const LENGTH: u64 = 30;
const MENUS: u64 = 10;

/// A session that has recorded one game of [`LENGTH`] ticks after
/// [`MENUS`] of menus, and is back in its menus.
fn viewer() -> Viewer {
    let dir = Temp::new();
    let rec = recorder_of(&dir, b"xbe");
    let queue = calls::shared();
    calls::lock(&queue).arm();
    rec.attach_calls(queue.clone());
    let returned = Arc::new(Mutex::new(Vec::new()));
    let why = Arc::new(Mutex::new(Vec::new()));
    let (seen, told) = (returned.clone(), why.clone());
    rec.on_return(move |id, reason| {
        seen.lock().unwrap().push(id.to_owned());
        told.lock().unwrap().push(reason.map(str::to_owned));
    });
    let menus = arena();
    for _ in 0..MENUS {
        rec.checkpoint(&menus);
    }
    let options = named(MODE_CAMPAIGN, 1, FIRST);
    let first = record_game(&rec, &options, [11, 12], LENGTH);
    let film = cuts(&rec).pop().expect("the game's film");
    Viewer { dir, rec, film, options, queue, returned, why, first }
}

impl Viewer {
    /// Watch the film: plan, arm, and let its game activate. Returns the
    /// game the film plays in.
    fn watch(&self) -> runtime::Guest {
        let planned = self.rec.plan_watch(&self.film, api::InitialView::default()).unwrap();
        self.rec.arm_watch(planned);
        let g = machine(&self.options, [999, 888]);
        self.rec.game_activated(&g);
        assert!(self.rec.watching());
        g
    }

    fn pending(&self) -> Vec<Call> {
        calls::lock(&self.queue).drain().into_iter().map(|(_, call)| call).collect()
    }
}

#[test]
fn a_session_records_a_game_watches_it_leaves_and_records_another_and_both_recordings_are_whole() {
    let v = viewer();
    let rec = &v.rec;
    let store = store(rec);
    assert_eq!(v.first, 1, "the film's tick 1 is its game's first update");

    // The viewer's setting is not the film's, which is recorded with the
    // default.
    store.run_as(SETTING, Setting::Bool(false)).unwrap();
    let planned = rec.plan_watch(&v.film, api::InitialView::default()).unwrap();
    assert_eq!(planned.length_ticks(), LENGTH);
    assert_eq!(
        planned.steps(),
        level_boot::game_steps(&level_boot::Request::recorded(&v.options).unwrap()).unwrap()
    );
    rec.arm_watch(planned);
    assert_eq!(store.get(SETTING), Some(Setting::Bool(true)), "the film's setting");
    assert!(!rec.watching(), "the film starts with its game");

    // Until its game activates the session is in its menus, which record
    // nothing.
    let menus = arena();
    for _ in 0..3 {
        rec.checkpoint(&menus);
    }
    assert_eq!(film_ticks(rec), None);

    let mut g = machine(&v.options, [999, 888]);
    rec.game_activated(&g);
    assert!(rec.watching());
    {
        let s = rec.lock();
        assert!(matches!(s.mode, Mode::Replay(..)) && s.play.is_some());
        assert!(!s.holds_in_game());
    }
    let mut ticks = 0;
    while tick(rec, &mut g, 0xee) {
        ticks += 1;
        assert!(ticks <= LENGTH, "the film ends with its last tick");
    }
    {
        let s = rec.lock();
        assert_eq!((ticks, s.failure.clone()), (LENGTH, None), "digests matched");
        assert!(s.complete && s.holds_in_game(), "the last tick is held");
        assert_eq!(s.tick, LENGTH);
    }

    // Leave: the main menu is queued, and the game is the film's until it loads.
    rec.end_film().unwrap();
    assert!(rec.watching() && !rec.lock().holds_in_game());
    assert_eq!(v.pending(), vec![Call::QueueGame { steps: crate::game_menu::steps() }]);
    rec.game_activated(&game(&block(MODE_MAINMENU, 0), [0, 0]));
    assert!(!rec.watching());
    assert_eq!(*v.returned.lock().unwrap(), vec![rec.film_id_of(&v.film)]);
    assert_eq!(store.get(SETTING), Some(Setting::Bool(false)), "the viewer's setting is back");
    assert_eq!(film_ticks(rec), None, "a film being watched is not recorded");
    assert_eq!(cuts(rec).len(), 1);

    // The next game records as if the film had not been watched.
    for _ in 0..5 {
        rec.checkpoint(&menus);
    }
    let second = named(MODE_MULTIPLAYER, 2, SECOND);
    let first = record_game(rec, &second, [21, 22], 20);
    assert_eq!(first, 1);
    rec.finish(true).unwrap();

    let films = cuts(rec);
    assert_eq!(films.len(), 2);
    let starts = |path: &Path| {
        let mut reader = film::file::FilmReader::open(std::fs::File::open(path).unwrap()).unwrap();
        let blocks = reader.game_starts.clone();
        blocks.iter().map(|b| reader.game_start_at(b).unwrap()).collect::<Vec<_>>()
    };
    let length = |path: &Path| FilmActions::open(path).unwrap().length_ticks();
    // Each film holds its own game from its tick 1: the ticks of the
    // watched film are in neither.
    let (a, b) = if starts(&films[0])[0].options == v.options {
        (&films[0], &films[1])
    } else {
        (&films[1], &films[0])
    };
    let (sa, sb) = (starts(a), starts(b));
    assert_eq!((sa.len(), sa[0].game.first_update, sa[0].options.clone()), (1, 1, v.options.clone()));
    assert_eq!(length(a), LENGTH);
    assert_eq!((sb.len(), sb[0].game.first_update), (1, 1));
    assert_eq!((sb[0].options.clone(), sb[0].random), (second, [21, 22]));
    assert_eq!(length(b), 20);
}

impl Session {
    /// The id a film's header names.
    fn film_id_of(&self, path: &Path) -> String {
        film::file::header_of(path).unwrap().meta.id
    }
}

#[test]
fn a_start_route_seek_queues_the_options_again_and_reaches_its_tick() {
    let v = viewer();
    let rec = &v.rec;
    let mut g = v.watch();
    for n in 0..25 {
        assert!(tick(rec, &mut g, n));
    }
    assert_eq!(rec.lock().tick, 25);

    // Behind the tick shown: the film starts over.
    let target = v.first + 4;
    rec.transport(api::SEEK, json!({ "tick": target })).unwrap();
    {
        let s = rec.lock();
        assert_eq!((s.tick, s.restart, s.seeking), (0, None, Some(target)));
        assert!(s.play.as_ref().unwrap().awaiting());
        assert_eq!(s.seek.as_ref().unwrap().source, api::SeekSource::Boot);
    }
    let steps = level_boot::game_steps(&level_boot::Request::recorded(&v.options).unwrap()).unwrap();
    assert_eq!(v.pending(), vec![Call::QueueGame { steps }]);

    // The game that runs until the options load is not the film's.
    assert!(tick(rec, &mut g, 0));
    assert_eq!(rec.lock().tick, 0);
    assert_eq!(rec.lock().failure, None);

    // The queued game activates and the film plays from its first update.
    let mut again = machine(&v.options, [5, 6]);
    rec.game_activated(&again);
    assert!(!rec.lock().play.as_ref().unwrap().awaiting());
    // Bounded, so a seek that never arrives fails instead of hanging.
    for _ in 0..=(target - v.first + 1) {
        if rec.lock().tick >= target {
            break;
        }
        assert!(tick(rec, &mut again, 0xee));
    }
    let s = rec.lock();
    assert_eq!((s.tick, s.seeking, s.failure.clone()), (target, None, None));
    // `watching()` takes the session's lock, which `s` holds.
    assert!(s.watch.is_some());
}

#[test]
fn a_cancelled_start_route_seek_goes_back_to_the_tick_it_left_and_holds_there() {
    let v = viewer();
    let rec = &v.rec;
    let mut g = v.watch();
    for n in 0..25 {
        assert!(tick(rec, &mut g, n));
    }
    let from = 25;
    rec.transport(api::SEEK, json!({ "tick": v.first + 4 })).unwrap();
    assert_eq!(v.pending().len(), 1);

    // Cancelled before it arrives: the game is queued again, for the tick
    // the seek left, and the film holds there.
    rec.transport(api::SEEK, json!({ "cancel": true })).unwrap();
    {
        let s = rec.lock();
        assert_eq!((s.seeking, s.restart, s.paused), (Some(from), None, true));
        assert_eq!(s.seek.as_ref().unwrap().target, from);
        assert!(s.play.as_ref().unwrap().awaiting());
    }
    assert_eq!(v.pending().len(), 1, "the game is queued again");
    let mut again = machine(&v.options, [5, 6]);
    rec.game_activated(&again);
    for _ in 0..=(from - v.first + 1) {
        if rec.lock().tick >= from {
            break;
        }
        assert!(tick(rec, &mut again, 0xee));
    }
    let s = rec.lock();
    assert_eq!((s.tick, s.seeking, s.failure.clone()), (from, None, None));
    assert!(s.holding());
}

#[test]
fn a_seek_ahead_runs_forward_from_the_tick_shown() {
    let v = viewer();
    let rec = &v.rec;
    let mut g = v.watch();
    for n in 0..5 {
        assert!(tick(rec, &mut g, n));
    }
    let target = v.first + 20;
    rec.transport(api::SEEK, json!({ "tick": target })).unwrap();
    {
        let s = rec.lock();
        assert_eq!((s.restart, s.seeking), (None, Some(target)));
        assert_eq!(s.seek.as_ref().unwrap().source, api::SeekSource::Forward);
        assert_eq!(s.demand().run_to, Some(target));
    }
    assert!(v.pending().is_empty(), "no game is queued");
    for _ in 0..=target {
        if rec.lock().tick >= target {
            break;
        }
        assert!(tick(rec, &mut g, 0xee));
    }
    let s = rec.lock();
    assert_eq!((s.tick, s.seeking, s.failure.clone()), (target, None, None));
    assert_eq!(s.demand().run_to, None);
}

#[test]
fn the_start_route_can_be_asked_for_and_a_seek_beyond_the_film_is_refused() {
    let v = viewer();
    let rec = &v.rec;
    let mut g = v.watch();
    assert!(tick(rec, &mut g, 0));
    let late = v.first + 10;
    rec.transport(api::SEEK, json!({ "tick": late, "source": "boot" })).unwrap();
    assert!(rec.lock().play.as_ref().unwrap().awaiting());
    assert_eq!(v.pending().len(), 1);
    assert!(rec.transport(api::SEEK, json!({ "tick": LENGTH + 1 })).is_err());
}

#[test]
fn theater_state_reports_the_route_asked_for_beside_the_route_taken() {
    let v = viewer();
    let rec = &v.rec;
    let mut g = v.watch();
    for n in 0..5 {
        assert!(tick(rec, &mut g, n));
    }
    // A seek ahead with no route asked for: forward, and nothing requested.
    let ahead = v.first + 10;
    let state = rec.transport(api::SEEK, json!({ "tick": ahead })).unwrap();
    assert_eq!(state["seek"]["source"], json!("forward"));
    assert!(state["seek"].get("requested").is_none(), "{state}");

    // The start asked for, though the target is ahead: the route taken and
    // the route asked for are both reported, by `theater.state` too.
    let state = rec.transport(api::SEEK, json!({ "tick": ahead + 5, "source": "boot" })).unwrap();
    assert_eq!(state["seek"]["source"], json!("boot"));
    assert_eq!(state["seek"]["requested"], json!("boot"));
    let state = rec.transport(api::STATE, json!({})).unwrap();
    assert_eq!(state["seek"]["requested"], json!("boot"), "{state}");
    let seek = rec.lock().seek_info().unwrap();
    assert_eq!(
        (seek.source, seek.requested),
        (api::SeekSource::Boot, Some(api::SeekRoute::Boot))
    );
}

#[test]
fn the_viewers_settings_come_back_when_the_film_never_starts_or_the_session_ends() {
    let v = viewer();
    let rec = &v.rec;
    let store = store(rec);
    store.run_as(SETTING, Setting::Bool(false)).unwrap();

    // Disarmed before its game.
    rec.arm_watch(rec.plan_watch(&v.film, api::InitialView::default()).unwrap());
    assert_eq!(store.get(SETTING), Some(Setting::Bool(true)));
    rec.disarm_watch();
    assert_eq!(store.get(SETTING), Some(Setting::Bool(false)));

    // Another game starts first: the film is not watched and the session
    // goes on recording.
    rec.arm_watch(rec.plan_watch(&v.film, api::InitialView::default()).unwrap());
    let other = machine(&named(MODE_MULTIPLAYER, 3, SECOND), [1, 2]);
    rec.game_activated(&other);
    assert!(!rec.watching());
    assert_eq!(store.get(SETTING), Some(Setting::Bool(false)));
    assert!(matches!(rec.lock().mode, Mode::Record(_)));

    // The session ends while the film plays.
    let mut other = v.watch();
    assert_eq!(store.get(SETTING), Some(Setting::Bool(true)));
    assert!(tick(rec, &mut other, 0));
    // One film at a time: another is refused until this one is left.
    let refused = rec.plan_watch(&v.film, api::InitialView::default()).err().unwrap();
    assert!(format!("{refused:#}").contains("already being watched"), "{refused:#}");
    rec.finish(true).unwrap();
    assert!(!rec.watching());
    assert_eq!(store.get(SETTING), Some(Setting::Bool(false)));
}

#[test]
fn a_film_armed_but_never_started_is_left_by_end_film() {
    let v = viewer();
    let rec = &v.rec;
    let store = store(rec);
    store.run_as(SETTING, Setting::Bool(false)).unwrap();
    rec.arm_watch(rec.plan_watch(&v.film, api::InitialView::default()).unwrap());
    assert_eq!(store.get(SETTING), Some(Setting::Bool(true)));
    rec.end_film().unwrap();
    assert_eq!(store.get(SETTING), Some(Setting::Bool(false)), "the viewer's setting is back");
    assert_eq!(v.pending(), vec![Call::QueueGame { steps: crate::game_menu::steps() }]);
    // The menu's activation opens the film's page again, saying why.
    assert!(v.returned.lock().unwrap().is_empty(), "not before the menu");
    rec.game_activated(&game(&block(MODE_MAINMENU, 0), [0, 0]));
    assert_eq!(*v.returned.lock().unwrap(), vec![rec.film_id_of(&v.film)]);
    assert_eq!(*v.why.lock().unwrap(), vec![Some(NOT_STARTED.to_owned())]);
    assert_eq!(rec.status().watch_failure.as_deref(), Some(NOT_STARTED));
    // Nothing is armed any more: its game does not start the film.
    rec.game_activated(&machine(&named(MODE_MULTIPLAYER, 3, SECOND), [1, 2]));
    assert!(!rec.watching());
}

#[test]
fn a_film_that_this_session_cannot_play_is_refused_before_anything_is_queued() {
    let v = viewer();
    let rec = &v.rec;
    // Not a film of this session's XBE.
    let other = Temp::new();
    let foreign = recorder_of(&other, b"another xbe");
    let menus = arena();
    for _ in 0..3 {
        foreign.checkpoint(&menus);
    }
    record_game(&foreign, &v.options, [1, 2], 5);
    let film = cuts(&foreign).pop().unwrap();
    let why = rec.plan_watch(&film, api::InitialView::default()).err().unwrap();
    assert!(format!("{why:#}").contains("different XBE"), "{why:#}");
    // No film file, so no game start.
    let why = rec
        .plan_watch(&v.dir.0.join("nothing.h2film"), api::InitialView::default())
        .err()
        .unwrap();
    assert_eq!(why.to_string(), NO_GAME_START);
    // A session that watches nothing has nothing to leave.
    assert!(!rec.watching() && rec.can_watch());
    assert!(rec.end_film().is_err());
    assert!(v.pending().is_empty());
}

#[test]
fn watch_and_end_are_methods_of_a_game_that_records_and_end_needs_a_film() {
    struct Empty;
    impl agent::Reader for Empty {
        fn status(&mut self) -> agent::GameStatus {
            Default::default()
        }
        fn objects(&mut self) -> Result<Vec<agent_proto::Object>, String> {
            Ok(Vec::new())
        }
    }
    let v = viewer();
    let a = agent::Agent::new();
    let (tx, rx) = std::sync::mpsc::sync_channel(8);
    let client = a.connect(tx);
    super::super::library_methods(
        &a,
        v.dir.0.clone(),
        v.dir.0.join("synthetic.xbe"),
        v.dir.0.clone(),
        v.dir.0.clone(),
        Installation::new(b"xbe", vec![], v.dir.0.clone()),
        Some(v.rec.clone()),
    );
    let call = |method: &str, params: Value| {
        a.submit(
            client,
            &json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string(),
        );
        a.on_tick(&mut Empty);
        serde_json::from_str::<Value>(&rx.try_recv().unwrap()).unwrap()
    };
    let answer = call(api::END, json!({}));
    assert_eq!(answer["error"]["code"], json!(agent_proto::code::UNAVAILABLE), "{answer}");
    assert!(answer["error"]["message"].as_str().unwrap().contains("no film"));
    // Transport requests with no film are the player process's, and there is none.
    let state = call(api::STATE, json!({}));
    assert_eq!(state["result"]["active"], json!(false), "{state}");

    let watching = v.watch();
    drop(watching);
    let ended = call(api::END, json!({}));
    assert_eq!(ended["result"]["leaving"], json!(true), "{ended}");
    let state = call(api::STATE, json!({}));
    assert_eq!(state["result"]["id"], json!(v.rec.film_id_of(&v.film)), "{state}");
}

#[test]
fn a_film_that_diverges_in_the_running_game_ends_like_end_film_and_the_game_goes_on() {
    let v = viewer();
    let rec = &v.rec;
    let store = store(rec);
    store.run_as(SETTING, Setting::Bool(false)).unwrap();
    let planned = rec.plan_watch(&v.film, api::InitialView::default()).unwrap();
    rec.arm_watch(planned);
    // The game's arena at its first update is not the one the film started
    // from.
    let mut g = machine(&v.options, [999, 888]);
    rec.game_activated(&g);
    assert!(rec.watching());
    g.set_u32(STATE, 0xbad0_bad0).unwrap();
    assert!(tick(rec, &mut g, 0));
    let why = rec.lock().failure.clone().expect("the start hash differs");
    assert!(why.contains("start hash"), "{why}");

    // The slice's end turns the failure into leaving the film: no error
    // for the guest, the main menu queued, the film's reason kept.
    rec.finish(false).expect("the guest goes on");
    assert_eq!(v.pending(), vec![Call::QueueGame { steps: crate::game_menu::steps() }]);
    {
        let s = rec.lock();
        assert!(s.watch.is_some() && s.failure.is_none() && !s.holds_in_game());
    }
    assert_eq!(rec.status().watch_failure, Some(why));
    rec.finish(false).expect("and keeps going while the menu loads");
    assert_eq!(store.get(SETTING), Some(Setting::Bool(true)), "the film's settings stay until the menu");

    rec.game_activated(&game(&block(MODE_MAINMENU, 0), [0, 0]));
    assert!(!rec.watching());
    assert_eq!(*v.returned.lock().unwrap(), vec![rec.film_id_of(&v.film)]);
    assert_eq!(store.get(SETTING), Some(Setting::Bool(false)), "the viewer's setting is back");
    // Nothing of the film was recorded: the library has the one game.
    assert_eq!(cuts(rec).len(), 1);
    assert!(rec.status().watch_failure.is_some(), "kept for the page");
    // Nothing is left that would stop the session: the slice loop stops on a
    // completed or failed playing state, a pending restart or seek, and a
    // closed window, and the recorder that came back has none of them.
    {
        let s = rec.lock();
        assert!(matches!(s.mode, Mode::Record(_)) && s.watch.is_none() && s.pacing.is_none());
        assert!(!s.complete && s.failure.is_none() && s.restart.is_none() && s.seeking.is_none());
    }
    rec.finish(false).expect("the recorder goes on at the menu");
    let menus = arena();
    rec.checkpoint(&menus);
    assert!(!rec.lock().complete);
}

// The session ring (`ring.rs`): a seek behind the tick shown loads the
// latest entry at or before its target and runs forward from it. The films
// here are short, so their rings take an entry every `RING_EVERY` ticks.

use crate::theater::ring::{Ring, fakes::Fake};
use std::collections::BTreeMap;

const RING_EVERY: u64 = 10;

/// Watch the film with a ring of an entry every [`RING_EVERY`] ticks whose
/// records and monitors are a fake's.
fn ring_watch(v: &Viewer) -> (runtime::Guest, Fake) {
    let g = v.watch();
    let fake = Fake::default();
    v.rec.lock().ring = Some(Ring::new(256 << 20, Box::new(fake.clone())).every(RING_EVERY));
    (g, fake)
}

/// A frame starts, as the pacing hook has it: a ring jump loads its entry,
/// or goes by the start route.
fn frame(rec: &Arc<Session>, g: &mut runtime::Guest) {
    if let Some(target) = rec.ring_frame(g) {
        rec.start_over(target);
    }
}

/// Play to film tick `to`, one tick a frame. Each tick's synthetic state is
/// kept in `states`, and must be what an earlier pass kept for it.
fn play_to(rec: &Arc<Session>, g: &mut runtime::Guest, to: u64, states: &mut BTreeMap<u64, u32>) {
    for _ in 0..=LENGTH + 1 {
        frame(rec, g);
        if rec.lock().tick >= to {
            return;
        }
        assert!(tick(rec, g, 0xee), "the film stopped: {:?}", rec.lock().failure);
        let at = rec.lock().tick;
        let state = g.u32(STATE).unwrap();
        if let Some(before) = states.insert(at, state) {
            assert_eq!(before, state, "tick {at} is not the straight run's");
        }
    }
    panic!("the film never reached tick {to}");
}

#[test]
fn a_seek_back_loads_the_latest_ring_entry_at_or_before_its_target_and_runs_forward_to_it() {
    let v = viewer();
    let rec = &v.rec;
    let (mut g, fake) = ring_watch(&v);
    let mut states = BTreeMap::new();
    play_to(rec, &mut g, 28, &mut states);
    let ring = rec.transport(api::KEYFRAMES, json!({})).unwrap();
    assert_eq!(ring["ring"], json!([10, 20]), "{ring}");
    assert!(ring["ring_bytes"].as_u64().unwrap() > 0);
    assert_eq!(ring["ring_cap"], json!(256u64 << 20));

    // Twice from the same entry, then from the film's held last tick.
    for (target, entry) in [(25, 20), (23, 20), (15, 10)] {
        if entry == 10 {
            play_to(rec, &mut g, LENGTH, &mut states);
            assert!(rec.lock().complete, "the film holds its last tick");
        }
        let from = rec.lock().tick;
        let state = rec.transport(api::SEEK, json!({ "tick": target })).unwrap();
        assert_eq!(state["seek"]["source"], json!("ring"), "{state}");
        assert_eq!(state["seeking"], json!(true));
        // The entry loads at the next frame's start: the film stands at it,
        // with its state.
        frame(rec, &mut g);
        assert_eq!(rec.lock().tick, entry);
        assert_eq!(g.u32(STATE).unwrap(), states[&entry]);
        let state = rec.transport(api::STATE, json!({})).unwrap();
        assert_eq!(state["seek"]["source"], json!("ring"), "{state}");
        assert_eq!(state["seek"]["from_tick"], json!(from));
        assert_eq!(state["seek"]["remaining_ticks"], json!(target - entry));
        assert!(state["seek"]["restore_ms"].is_u64(), "{state}");
        // On to the target, with the film's digests checked and the
        // straight run's states.
        play_to(rec, &mut g, target, &mut states);
        let s = rec.lock();
        assert_eq!((s.tick, s.seeking, s.failure.clone(), s.complete), (target, None, None, false));
    }
    assert!(v.pending().is_empty(), "no game was queued");
    assert_eq!(fake.puts(), 3, "the monitors went back with each load");
}

#[test]
fn a_seek_with_no_ring_entry_at_or_before_its_target_or_that_asks_for_the_start_takes_the_start_route() {
    let v = viewer();
    let rec = &v.rec;
    let (mut g, _) = ring_watch(&v);
    let mut states = BTreeMap::new();
    play_to(rec, &mut g, 15, &mut states);
    assert_eq!(rec.transport(api::KEYFRAMES, json!({})).unwrap()["ring"], json!([10]));

    // The start asked for, though the ring has an entry for the target.
    let state = rec.transport(api::SEEK, json!({ "tick": 12, "source": "boot" })).unwrap();
    assert_eq!(state["seek"]["source"], json!("boot"), "{state}");
    assert_eq!(v.pending().len(), 1, "the film's game is queued again");
    let mut again = machine(&v.options, [5, 6]);
    rec.game_activated(&again);
    play_to(rec, &mut again, 12, &mut states);

    // No entry at or before the target.
    let state = rec.transport(api::SEEK, json!({ "tick": 5 })).unwrap();
    assert_eq!(state["seek"]["source"], json!("boot"), "{state}");
    assert!(state["seek"].get("restore_ms").is_none(), "{state}");
    assert_eq!(v.pending().len(), 1, "the film's game is queued again");
    assert!(rec.lock().play.as_ref().unwrap().awaiting());

    // The ring is the film's, not the game's: once the film's game runs
    // again, a jump loads the entry the first game took.
    let mut third = machine(&v.options, [7, 8]);
    rec.game_activated(&third);
    play_to(rec, &mut third, 14, &mut states);
    let state = rec.transport(api::SEEK, json!({ "tick": 11 })).unwrap();
    assert_eq!(state["seek"]["source"], json!("ring"), "{state}");
    frame(rec, &mut third);
    assert_eq!((rec.lock().tick, third.u32(STATE).unwrap()), (10, states[&10]));
    play_to(rec, &mut third, 11, &mut states);
    assert_eq!(rec.lock().failure, None);
    assert!(v.pending().is_empty());
}

#[test]
fn a_ring_entry_that_fails_its_hash_drops_the_ring_and_the_jump_takes_the_start_route() {
    let v = viewer();
    let rec = &v.rec;
    let (mut g, _) = ring_watch(&v);
    let mut states = BTreeMap::new();
    play_to(rec, &mut g, 25, &mut states);
    rec.lock().ring.as_mut().unwrap().spoil(20);
    let state = rec.transport(api::SEEK, json!({ "tick": 22 })).unwrap();
    assert_eq!(state["seek"]["source"], json!("ring"), "{state}");

    frame(rec, &mut g);
    let state = rec.transport(api::STATE, json!({})).unwrap();
    assert_eq!(state["seek"]["source"], json!("boot"), "{state}");
    assert_eq!(state["seek"]["target"], json!(22));
    assert_eq!(v.pending().len(), 1, "the film's game is queued again");
    let ring = rec.transport(api::KEYFRAMES, json!({})).unwrap();
    assert_eq!(ring["ring"], json!([]), "{ring}");
    assert!(ring["off"].as_str().is_some_and(|why| why.contains("differs")), "{ring}");
    assert_eq!(rec.lock().failure, None);

    // The film plays from its game's start to the target, and the ring
    // stays off for it.
    let mut again = machine(&v.options, [5, 6]);
    rec.game_activated(&again);
    play_to(rec, &mut again, 22, &mut states);
    let state = rec.transport(api::SEEK, json!({ "tick": 21 })).unwrap();
    assert_eq!(state["seek"]["source"], json!("boot"), "{state}");
}

#[test]
fn a_divergence_just_after_a_ring_load_drops_the_ring_and_the_jump_takes_the_start_route() {
    let v = viewer();
    let rec = &v.rec;
    let (mut g, _) = ring_watch(&v);
    play_to(rec, &mut g, 25, &mut BTreeMap::new());
    rec.transport(api::SEEK, json!({ "tick": 24 })).unwrap();
    frame(rec, &mut g);
    assert_eq!(rec.lock().tick, 20);

    // The loaded state is not the film's: the next digest differs.
    g.set_u32(STATE, 0xbad0_bad0).unwrap();
    assert!(tick(rec, &mut g, 0xee));
    {
        let s = rec.lock();
        assert_eq!(s.failure, None, "the divergence is the ring's, not the film's");
        let seek = s.seek.as_ref().unwrap();
        assert_eq!((seek.source, seek.target), (api::SeekSource::Boot, 24));
        assert!(s.play.as_ref().unwrap().awaiting());
        let off = s.keyframes().off.unwrap_or_default();
        assert!(off.contains("diverged"), "{off}");
    }
    assert_eq!(v.pending().len(), 1, "the film's game is queued again");
}

#[test]
fn a_cancelled_ring_jump_holds_the_tick_it_left_and_keyframes_answer_with_no_ring() {
    let v = viewer();
    let rec = &v.rec;
    let (mut g, _) = ring_watch(&v);
    play_to(rec, &mut g, 25, &mut BTreeMap::new());
    rec.transport(api::SEEK, json!({ "tick": 21 })).unwrap();
    // Cancelled before its entry loads: nothing is loaded and the film
    // holds the tick it left.
    rec.transport(api::SEEK, json!({ "cancel": true })).unwrap();
    frame(rec, &mut g);
    {
        let s = rec.lock();
        assert_eq!((s.tick, s.seeking, s.paused), (25, None, true));
        assert!(s.seek.is_none() && !s.ring_pending());
    }
    // A player with no ring says so.
    rec.lock().ring = None;
    let ring = rec.transport(api::KEYFRAMES, json!({})).unwrap();
    assert_eq!(ring["ring"], json!([]));
    assert!(ring["off"].is_string(), "{ring}");
}

#[test]
fn a_film_is_watched_from_no_lobby_so_a_forge_lobby_does_not_reach_its_game() {
    use crate::lobby_start::{self, Mode as LobbyMode};
    let v = viewer();
    // The viewer is in a Forge lobby when they watch.
    lobby_start::set_mode(LobbyMode::Forge);
    assert!(lobby_start::forge_session());
    v.rec.arm_watch(v.rec.plan_watch(&v.film, api::InitialView::default()).unwrap());
    // At the film's activation the lobby is gone: no Forge swap of the
    // record, no Forge editor.
    assert_eq!(lobby_start::mode(), LobbyMode::Multiplayer);
    assert!(!lobby_start::forge_session());
}

#[test]
fn a_film_whose_game_comes_back_to_the_main_menu_fails_and_its_page_opens_again() {
    let v = viewer();
    let rec = &v.rec;
    let store = store(rec);
    store.run_as(SETTING, Setting::Bool(false)).unwrap();
    rec.arm_watch(rec.plan_watch(&v.film, api::InitialView::default()).unwrap());
    assert_eq!(rec.armed_film(), Some(rec.film_id_of(&v.film)));

    // The film's options were queued over the main menu, and the menu
    // activated again instead of the film's game.
    rec.game_activated(&game(&block(MODE_MAINMENU, 0), [0, 0]));
    assert!(!rec.watching() && rec.armed_film().is_none(), "the film is given up");
    assert_eq!(store.get(SETTING), Some(Setting::Bool(false)), "the viewer's setting is back");
    assert_eq!(*v.returned.lock().unwrap(), vec![rec.film_id_of(&v.film)]);
    assert_eq!(*v.why.lock().unwrap(), vec![Some(NOT_LOADED.to_owned())]);
    assert_eq!(rec.status().watch_failure.as_deref(), Some(NOT_LOADED));
    assert!(matches!(rec.lock().mode, Mode::Record(_)), "the recorder goes on");

    // The menu activating again with nothing armed opens nothing.
    rec.game_activated(&game(&block(MODE_MAINMENU, 0), [0, 0]));
    assert_eq!(v.returned.lock().unwrap().len(), 1);

    // A film the viewer leaves reopens its page with no reason.
    let _film = v.watch();
    rec.end_film().unwrap();
    rec.game_activated(&game(&block(MODE_MAINMENU, 0), [0, 0]));
    assert_eq!(v.why.lock().unwrap().last(), Some(&None));
}

#[test]
fn watch_from_the_main_menu_queues_the_films_game_and_its_transport_waits_for_it() {
    struct Empty;
    impl agent::Reader for Empty {
        fn status(&mut self) -> agent::GameStatus {
            Default::default()
        }
        fn objects(&mut self) -> Result<Vec<agent_proto::Object>, String> {
            Ok(Vec::new())
        }
    }
    let v = viewer();
    let rec = &v.rec;
    let id = rec.film_id_of(&v.film);
    let a = agent::Agent::new();
    let (tx, rx) = std::sync::mpsc::sync_channel(8);
    let client = a.connect(tx);
    super::super::library_methods(
        &a,
        v.dir.0.clone(),
        v.dir.0.join("synthetic.xbe"),
        v.dir.0.clone(),
        v.dir.0.clone(),
        Installation::new(b"xbe", vec![], v.dir.0.clone()),
        Some(rec.clone()),
    );
    let state = || {
        a.submit(
            client,
            &json!({"jsonrpc":"2.0","id":1,"method":api::STATE,"params":{}}).to_string(),
        );
        a.on_tick(&mut Empty);
        serde_json::from_str::<Value>(&rx.try_recv().unwrap()).unwrap()
    };

    // At the main menu Watch queues the film's own options as the next
    // game, the path every map load from the menu takes, and arms it.
    rec.game_activated(&game(&block(MODE_MAINMENU, 0), [0, 0]));
    let planned = rec.plan_watch(&v.film, api::InitialView::default()).unwrap();
    let steps = level_boot::game_steps(&level_boot::Request::recorded(&v.options).unwrap()).unwrap();
    assert_eq!(planned.steps(), steps, "the film's map and options");
    rec.arm_watch(planned);
    assert_eq!(rec.armed_film(), Some(id.clone()));

    // Until the film's game activates its transport is loading, not
    // absent: an `active:false` answer would draw the bar over the menu,
    // take its pads and keep the menu's 60 s wait from running.
    let loading = state();
    assert_eq!(loading["error"]["code"], json!(agent_proto::code::UNAVAILABLE), "{loading}");
    assert!(loading["error"]["message"].as_str().unwrap().contains("loading"), "{loading}");

    // The film's game activates: the film plays and its transport answers.
    let mut film = machine(&v.options, [999, 888]);
    rec.game_activated(&film);
    assert!(rec.watching() && rec.armed_film().is_none());
    assert!(tick(rec, &mut film, 0));
    let playing = state();
    assert_eq!(playing["result"]["id"], json!(id), "{playing}");
    assert!(v.returned.lock().unwrap().is_empty(), "nothing failed");
}
