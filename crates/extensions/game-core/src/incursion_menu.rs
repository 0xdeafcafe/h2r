//! Incursion is a standalone Custom Games game type with script Quick Options.
//! Solo Split Screen queues a local game. Network lobbies hand off to a
//! private desktop session, so the Director always runs offline.

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};

use bots::{lobby, phantom::session::at};
use guest_layout::GuestMemory;
use hooks::{Call, Flow};
use runtime::GuestFault;
use variants::record::{GameVariant, RECORD_SIZE};

use crate::lobby_tabs::{Place, RetailMode, header};
use crate::ui_kit::input::Input;
#[cfg(feature = "rules")]
use crate::variant_quick;
use crate::{lobby_start, skulls};

/// The selected variant with the same effective block Quick Options edits.
pub type Options = [u8; RECORD_SIZE];
mod local;
pub use local::{install_finish, install_launch, install_queue, install_started, local_day_night, prepare_map};
#[cfg(feature = "rules")]
pub(crate) use local::local_owned;

type Selection = (Options, Place);
type NetworkLaunch = dyn Fn(Options) -> Result<(), String> + Send + Sync;
type Attempt = Option<(Options, Result<(), String>)>;
static NETWORK: OnceLock<Box<NetworkLaunch>> = OnceLock::new();
static BLOCKED: OnceLock<&'static str> = OnceLock::new();
static PRIVATE_LOADED: AtomicBool = AtomicBool::new(false);

pub(crate) fn private_loaded() {
    PRIVATE_LOADED.store(true, Ordering::Relaxed);
}

/// Explain why an externally managed game cannot restart itself.
pub fn unavailable(reason: &'static str) {
    let _ = BLOCKED.set(reason);
}
type Preflight = dyn Fn(bool) -> Result<bool, String> + Send + Sync;
static PREFLIGHT: OnceLock<Box<Preflight>> = OnceLock::new();
static QUEUED: Mutex<Option<Selection>> = Mutex::new(None);

/// A solo menu start owns the loaded map directly. A private desktop
/// launch requests zero peers. Editor and lab hosts supply their own worlds.
pub fn local_director(m: &dyn GuestMemory) -> bool {
    match crate::editor_bots::requested() {
        Some(r) => r.count == 0 && BLOCKED.get().is_none(),
        None => local::local_owned(m),
    }
}

pub fn private_loading() -> bool {
    crate::editor_bots::requested().is_some_and(|r| r.count == 0)
        && !PRIVATE_LOADED.load(Ordering::Relaxed)
}
static LAST: Mutex<Attempt> = Mutex::new(None);

/// Installed only by a desktop play session that can restart into private play.
pub fn install_network_launch(callback: impl Fn(Options) -> Result<(), String> + Send + Sync + 'static) {
    assert!(
        NETWORK.set(Box::new(callback)).is_ok(),
        "Incursion launcher already installed"
    );
}

/// Prepare the Director and local map without blocking the lobby. False
/// means work is pending. Only an explicit Start retries after a failure.
pub fn install_preflight(callback: impl Fn(bool) -> Result<bool, String> + Send + Sync + 'static) {
    assert!(
        PREFLIGHT.set(Box::new(callback)).is_ok(),
        "Incursion preflight already installed"
    );
}

#[cfg(not(feature = "rules"))]
fn selected(_: &GameVariant) -> Option<Options> {
    None
}

#[cfg(feature = "rules")]
fn selected(v: &GameVariant) -> Option<Options> {
    static PREFIX: OnceLock<[u8; 8]> = OnceLock::new();
    let block = variant_quick::block_of(v);
    let script = variants::ext::Ext::in_effect(&block).script;
    if script.mode != variants::ext::Mode::Rules {
        return None;
    }
    let id = PREFIX.get_or_init(|| {
        let ir = ::rules::compile(::rules::builtin::INCURSION).expect("built-in Incursion script");
        ir.id().0[..8].try_into().unwrap()
    });
    if script.prefix != *id {
        return None;
    }
    let mut record = *v.bytes();
    record[variants::ext::AT..][..variants::ext::LEN].copy_from_slice(&block);
    Some(record)
}

pub(crate) fn is_incursion(v: &GameVariant) -> bool {
    selected(v).is_some()
}

// Other lobbies can retain the custom game's record while their own
// playlist, campaign or wave set controls Start. Forge still exposes
// Change Rules and needs to refuse Incursion explicitly.
pub(crate) fn custom(m: &dyn GuestMemory) -> bool {
    lobby_start::mode() != lobby_start::Mode::Firefight
        && header::retail_now(m) == Some(RetailMode::Custom)
}

const PROFILE: &str = "Sign in on controller one to start Incursion.";
const LOCAL: &str = "Sign out other local players to start Incursion.";
const SOLO: &str = "Start Incursion in a lobby with no other players or consoles.";
const HOST: &str = "You must host and lead the party to start Incursion.";
const COUNTDOWN: &str = "Cancel the countdown before starting Incursion.";
const SESSION: &str = "Waiting for the Custom Games lobby to be ready.";
const CUSTOM: &str = "Choose Custom Games for Incursion.";
const UNAVAILABLE: &str = "This session cannot launch Incursion. Open the game with h2 play.";
const STARTING: &str = "Incursion  |  Preparing your expedition...";

fn expedition_summary(bits: u32) -> String {
    let task = ["Varied objectives", "Sweep the deck", "Recover intel", "Extract at either point"][(bits & 3) as usize];
    let route = match bits >> 2 {
        0 => "Varied exits",
        1 => "Tunnels",
        2 => "Open passes",
        _ => return "Choose a valid exit in Quick Options.".into(),
    };
    format!("Solo offline  |  {task}  |  {route}\nStart Game generates your route.")
}

/// The private starter seats controller zero only. A network lobby must
/// belong to this player and have no other players or peers to leave behind.
fn eligible(m: &dyn GuestMemory, mode: lobby_start::Mode) -> Result<(), &'static str> {
    if mode != lobby_start::Mode::Multiplayer || header::retail_now(m) != Some(RetailMode::Custom) {
        return Err(CUSTOM);
    }
    for i in 0..skulls::LOCAL_PLAYERS {
        let flags = m
            .u32(skulls::SLOTS + i * skulls::SLOT_STRIDE)
            .map_err(|_| PROFILE)?;
        if (flags & skulls::SLOT_SIGNED_IN != 0) != (i == 0) {
            return Err(if i == 0 { PROFILE } else { LOCAL });
        }
    }
    if m.u8(lobby::NETWORKING).map_err(|_| SESSION)? == 0 {
        return Ok(());
    }
    // Split Screen also creates a local squad (0x199df9). Networking can
    // be initialized even though class 0 has no remote peer membership.
    let s = m.u32(lobby::SESSION).map_err(|_| SESSION)?;
    if s == 0 {
        return Err(SESSION);
    }
    let read = |offset| {
        m.u32(s.checked_add(offset).ok_or(SESSION)?)
            .map_err(|_| SESSION)
    };
    let class = read(crate::variant_ext::SESSION_NETWORK_CLASS)?;
    if class > 2 || (class == 0 && read(at::PROTOCOL)? != 0) {
        return Err(SESSION);
    }
    let players = read(at::PLAYER_COUNT)?;
    let peers = read(at::PEER_COUNT)?;
    if players > 1 || peers > 1 {
        return Err(SOLO);
    }
    let facts = lobby::facts(m).map_err(|_| SESSION)?;
    if !lobby::pregame(&facts) {
        return Err(SESSION);
    }
    if facts.countdown.is_some() {
        return Err(COUNTDOWN);
    }
    if class == 0 && peers == 0 {
        return Ok(());
    }
    if players != 1 || peers != 1 {
        return Err(SESSION);
    }
    if !facts.leader || read(at::HOST_PEER)? != read(at::LOCAL_PEER)? {
        return Err(HOST);
    }
    Ok(())
}

fn available(m: &dyn GuestMemory) -> Result<Place, &'static str> {
    // The automatic host briefly shows the same lobby with the same rule.
    // A second Start there would restart the game while it is loading.
    if private_loading() {
        return Err("Incursion  |  Loading the starting area...");
    }
    let place = header::place_now(m).ok_or(SESSION)?;
    if !(match place {
        Place::SplitScreen => local::installed(),
        _ => NETWORK.get().is_some(),
    }) {
        return Err(BLOCKED.get().copied().unwrap_or(UNAVAILABLE));
    }
    if !bots::phantom::global().is_empty() {
        return Err("Remove Clankers before starting Incursion.");
    }
    #[cfg(feature = "rules")]
    if variant_quick::page::changes().waiting() {
        return Err("Waiting for Quick Options. Press Start again.");
    }
    eligible(m, lobby_start::mode())?;
    Ok(place)
}

fn ready(m: &dyn GuestMemory) -> Result<Place, &'static str> {
    if matches!(&*LAST.lock().unwrap_or_else(|e| e.into_inner()), Some((_, Ok(())))) {
        return Err(STARTING);
    }
    available(m)
}

pub(crate) fn status(m: &dyn GuestMemory) -> Option<String> {
    let v = crate::pause_change_map::lobby_variant(m)?;
    let options = selected(&v)?;
    if !custom(m) {
        return None;
    }
    let place = match ready(m) {
        Ok(place) => place,
        Err(why) => return Some(why.into()),
    };
    if let Some(check) = PREFLIGHT.get() {
        match check(false) {
            Err(why) => return Some(why),
            Ok(false) => {
                let queued = QUEUED.lock().unwrap_or_else(|e| e.into_inner());
                return Some(if queued.as_ref() == Some(&(options, place)) {
                    "Preparing Incursion. Leave the lobby to cancel."
                } else {
                    "Preparing Incursion. Press Start to launch when ready."
                }.into());
            }
            Ok(true) => {}
        }
    }
    let last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    Some(match last.as_ref() {
        Some((_, Ok(()))) => STARTING.into(),
        Some((old, Err(why))) if old == &options => why.clone(),
        _ => expedition_summary(GameVariant::from_bytes(&options).ok()?.ext().script.options),
    })
}

// A on the list goes to row zero first. A/Start on the lobby itself
// arrives as a button event. Leave unsigned controllers to the join UI.
fn pressed(m: &dyn GuestMemory, esp: u32, row: bool) -> Option<u32> {
    let item = m.u32(esp.checked_add(4)?).ok()?;
    let event = if row {
        let word = m.u32(esp.checked_add(8)?).ok()?;
        if m.u16(word).ok()? != 0 {
            return None;
        }
        m.u32(item).ok()?
    } else {
        let key = Input::from_event(m.u32(item).ok()?, m.u32(item.checked_add(8)?).ok()?)?;
        if !matches!(key, Input::A | Input::Start) {
            return None;
        }
        item
    };
    let port = m.u32(event.checked_add(4)?).ok()?;
    if port >= skulls::LOCAL_PLAYERS {
        return None;
    }
    let flags = m.u32(skulls::SLOTS + port * skulls::SLOT_STRIDE).ok()?;
    (flags & skulls::SLOT_SIGNED_IN != 0).then_some(port)
}

pub(crate) fn start(c: &mut Call, row: bool) -> Result<Flow, GuestFault> {
    let (options, allowed) = {
        let mem = c.ctx.runtime().memory();
        let Some(port) = pressed(&*mem, c.cpu.esp, row) else {
            return Ok(Flow::Continue);
        };
        let Some(record) = crate::pause_change_map::lobby_variant(&*mem) else {
            return Ok(Flow::Continue);
        };
        let Some(options) = selected(&record) else {
            return Ok(Flow::Continue);
        };
        if !custom(&*mem) {
            return Ok(Flow::Continue);
        }
        (options, ready(&*mem).ok().filter(|_| port == 0))
    };
    if let Some(place) = allowed {
        let ready = PREFLIGHT.get().map_or(Ok(true), |check| check(true));
        *QUEUED.lock().unwrap_or_else(|e| e.into_inner()) =
            matches!(ready, Ok(false)).then_some((options, place));
        if matches!(ready, Ok(true)) {
            dispatch((options, place));
        }
    }
    // Consume a refused Start too. No guest countdown, including on failure.
    c.cpu.eax = 1;
    Ok(Flow::Return(c.ret(if row { 8 } else { 4 })?))
}

pub(crate) fn cancel_start() {
    *QUEUED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    local::cancel_start();
}

fn take_prepared(
    queued: &mut Option<Selection>,
    current: Option<Selection>,
    check: impl FnOnce() -> Result<bool, String>,
) -> Option<Selection> {
    if current.is_none() || current != *queued {
        *queued = None;
        return None;
    }
    match check() {
        Ok(false) => None,
        Ok(true) => queued.take(),
        Err(_) => {
            *queued = None;
            None
        }
    }
}

// A Start during preparation belongs to this exact selection and a solo
// lobby. Recheck both on every tick, including the tick that launches.
pub(crate) fn advance(o: &hooks::Obs) {
    if QUEUED.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
        return;
    }
    let current = current_selection(&*o.guest());
    let options = take_prepared(
        &mut QUEUED.lock().unwrap_or_else(|e| e.into_inner()),
        current,
        || PREFLIGHT.get().map_or(Ok(true), |check| check(false)),
    );
    if let Some(selection) = options {
        dispatch(selection);
    }
}

fn current_selection(m: &dyn GuestMemory) -> Option<Selection> {
    let ui = crate::ui_watch::read(&crate::layout_glue::ReadGm(m));
    if ui.dialog.is_some() || !ui.top.is_some_and(|s| s.id == crate::lobby_options::SCREEN) {
        return None;
    }
    let place = available(m).ok()?;
    let record = crate::pause_change_map::lobby_variant(m)?;
    Some((selected(&record)?, place))
}

fn dispatch((options, place): Selection) {
    request(&LAST, options, &|bytes| match place {
        Place::SplitScreen => local::enqueue(bytes),
        Place::SystemLink | Place::XboxLive => NETWORK.get().ok_or(UNAVAILABLE)?(bytes),
    });
}

fn request(last: &Mutex<Attempt>, options: Options, launch: &dyn Fn(Options) -> Result<(), String>) {
    {
        let mut attempt = last.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(&*attempt, Some((_, Ok(())))) {
            return;
        }
        // Claim this press before invoking the desktop host without either lock.
        *attempt = Some((options, Ok(())));
    }
    if let Err(why) = launch(options) {
        logging::warn!(target: "incursion", "Start refused: {why}");
        *last.lock().unwrap_or_else(|e| e.into_inner()) = Some((options, Err(why)));
    }
}

#[cfg(all(test, feature = "rules"))]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use lobby_start::Mode;

    fn solo() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.put_u8(lobby::NETWORKING, 0)
            .put_u32(lobby::SESSION_TYPE, 1)
            .map(skulls::SLOTS, skulls::SLOT_STRIDE * skulls::LOCAL_PLAYERS)
            .put_u32(skulls::SLOTS, skulls::SLOT_SIGNED_IN);
        m
    }

    #[test]
    fn exact_script_and_quick_options_survive_the_handoff() {
        let ir = ::rules::compile(::rules::builtin::INCURSION).unwrap();
        let mut record = variants::portable::record_for(&ir, &[]).unwrap();
        let mut impostor = GameVariant::blank(variants::record::GameType::Slayer);
        impostor.set_name("Incursion").unwrap();
        assert!(selected(&impostor).is_none());
        record.set_name("My expedition").unwrap();
        let rows = variant_quick::dialog_rows_with(&record, &ir, None);
        // The cycle is the last row: the expedition has its own hours, so
        // it offers no time of day.
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[5].name, "day_night");
        for (i, pick) in [(0, 3), (1, 2), (5, 1)] {
            record = variant_quick::page::change(&record, &ir, &rows[i], pick).unwrap();
        }
        let bytes = selected(&record).unwrap();
        let v = GameVariant::from_bytes(&bytes).unwrap();
        assert_eq!(v.ext().script.options, 11);
        assert!(expedition_summary(11).contains("Extract at either point  |  Open passes"));
        assert!(expedition_summary(6).contains("Recover intel  |  Tunnels"));
        assert!(expedition_summary(0).contains("Solo offline"));
        assert!(v.ext().day_night);
        assert_eq!(record.bytes(), &bytes);
        assert!(crate::pause_change_map::game_types::listed(v).is_none());
    }

    #[test]
    fn split_screen_requires_player_one_alone_in_custom_games() {
        let mut m = solo();
        assert_eq!(eligible(&m, Mode::Multiplayer), Ok(()));
        assert_eq!(eligible(&m, Mode::Forge), Err(CUSTOM));
        m.put_u32(skulls::SLOTS + skulls::SLOT_STRIDE, skulls::SLOT_SIGNED_IN);
        assert_eq!(eligible(&m, Mode::Multiplayer), Err(LOCAL));
        m.put_u32(skulls::SLOTS, 0);
        assert_eq!(eligible(&m, Mode::Multiplayer), Err(PROFILE));
    }

    #[test]
    fn local_system_link_and_live_squads_require_a_solo_host_before_countdown() {
        let s = 0x300000;
        for (class, session_type) in [(0, 1), (1, 1), (2, 1), (2, 2)] {
            let mut m = solo();
            m.map(s, 0x8000)
                .put_u8(lobby::NETWORKING, 1)
                .put_u32(lobby::SESSION_TYPE, session_type)
                .put_u8(lobby::LOBBY_ON, 1)
                .put_u32(lobby::MAP_FAILED_HERE, 0)
                .put_u32(lobby::SESSION, s)
                .put_u32(s + at::STATE, 5)
                .put_u32(s + at::PLAYER_COUNT, 1)
                .put_u32(s + at::PEER_COUNT, 1)
                .put_u32(s + crate::variant_ext::SESSION_NETWORK_CLASS, class)
                .put_u16(
                    s + crate::coop_probe::layout::DIFFICULTY,
                    crate::coop_probe::NO_DIFFICULTY,
                );
            assert_eq!(eligible(&m, Mode::Multiplayer), Ok(()));
            if class == 0 {
                m.put_u32(s + at::PROTOCOL, 1);
                assert_eq!(eligible(&m, Mode::Multiplayer), Err(SESSION));
                m.put_u32(s + at::PROTOCOL, 0);
            }
            m.put_u32(s + at::PEER_COUNT, 2);
            assert_eq!(eligible(&m, Mode::Multiplayer), Err(SOLO));
            m.put_u32(s + at::PEER_COUNT, 1)
                .put_u32(s + at::PLAYER_COUNT, 2);
            assert_eq!(eligible(&m, Mode::Multiplayer), Err(SOLO));
            m.put_u32(s + at::PLAYER_COUNT, 1)
                .put_u32(s + at::HOST_PEER, 1);
            assert_eq!(eligible(&m, Mode::Multiplayer), Err(HOST));
            m.put_u32(s + at::HOST_PEER, 0)
                .put_u32(s + lobby::LEADER_PEER, 1);
            assert_eq!(eligible(&m, Mode::Multiplayer), Err(HOST));
            m.put_u32(s + lobby::LEADER_PEER, 0)
                .put_u8(s + lobby::COUNTDOWN, 1);
            assert_eq!(eligible(&m, Mode::Multiplayer), Err(COUNTDOWN));
            m.put_u8(s + lobby::COUNTDOWN, 0)
                .put_u32(s + at::PEER_COUNT, 0);
            assert_eq!(
                eligible(&m, Mode::Multiplayer),
                if class == 0 { Ok(()) } else { Err(SESSION) }
            );
            m.put_u32(s + crate::variant_ext::SESSION_NETWORK_CLASS, 3);
            assert_eq!(eligible(&m, Mode::Multiplayer), Err(SESSION));
        }
    }

    #[test]
    fn row_and_controller_start_leave_setup_and_joining_alone() {
        let mut m = solo();
        let (esp, item, row, event) = (0x1100, 0x2200, 0x3300, 0x4400);
        m.put_u32(esp + 4, item)
            .put_u32(item, event)
            .put_u32(esp + 8, row)
            .put_u16(row, 0)
            .put_u32(event + 4, 0);
        assert_eq!(pressed(&m, esp, true), Some(0));
        m.put_u16(row, 1);
        assert_eq!(pressed(&m, esp, true), None);
        m.put_u32(esp + 4, event);
        for key in [Input::Start, Input::A, Input::X, Input::B] {
            let (kind, button) = key.event();
            m.put_u32(event, kind).put_u32(event + 8, button);
            assert_eq!(
                pressed(&m, esp, false),
                matches!(key, Input::Start | Input::A).then_some(0)
            );
        }
        m.put_u32(event + 4, 1)
            .put_u32(event + 8, Input::Start.event().1);
        assert_eq!(pressed(&m, esp, false), None);
    }

    #[test]
    fn a_queued_start_requires_the_same_eligible_lobby_until_completion() {
        let selected = Some(([5; RECORD_SIZE], Place::SplitScreen));
        let mut queued = selected;
        assert_eq!(take_prepared(&mut queued, selected, || Ok(false)), None);
        assert_eq!(take_prepared(&mut queued, selected, || Ok(true)), selected);
        assert_eq!(take_prepared(&mut queued, selected, || panic!("duplicate")), None);
        for current in [None, Some(([6; RECORD_SIZE], Place::SplitScreen)), Some(([5; RECORD_SIZE], Place::SystemLink))] {
            let mut queued = selected;
            assert_eq!(take_prepared(&mut queued, current, || panic!("cancelled")), None);
            assert!(queued.is_none());
        }
        let mut queued = selected;
        assert_eq!(take_prepared(&mut queued, selected, || Err("failed".into())), None);
        assert!(queued.is_none());
    }

    #[test]
    fn refusal_can_retry_and_success_is_single_shot() {
        let last = Mutex::new(None);
        let options = [5; RECORD_SIZE];
        request(&last, options, &|_| Err("Checking editor".into()));
        assert!(matches!(&*last.lock().unwrap(), Some((_, Err(_)))));
        request(&last, options, &|bytes| {
            assert_eq!(bytes, [5; RECORD_SIZE]);
            Ok(())
        });
        request(&last, options, &|_| panic!("duplicate restart"));
    }
}
