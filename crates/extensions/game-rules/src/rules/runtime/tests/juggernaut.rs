//! Juggernaut's built-in on the host: the role is dealt as each round starts
//! (`on round_start`: the first from the start, each later one from the
//! engine's round reset) and passed on when its holder quits (`on quit`,
//! then `on tick`). The VM holds the role (`Vm::ext().role_mask`) and no
//! engine setter is called (`rules::roles`): the roster's holder is the
//! script's `juggernaut`, the mask names that player alone, and the trait
//! answers the host replicates are the holder's.

use super::*;
use crate::rules::roles;

const JUGGERNAUT: u8 = 7;
const SCRIPT: i32 = ::rules::SCRIPT_INDEX as i32;

fn juggernaut() -> &'static Builtin {
    builtins().iter().find(|b| b.engine == JUGGERNAUT).expect("the built-in Juggernaut")
}

/// A game on the script index whose record names the built-in Juggernaut.
fn game() -> (FakeGuest, [u32; 2]) {
    guest(block(prefix(&juggernaut().id), 0), SCRIPT)
}

/// Takes player `slot` off the roster as the engine does before its
/// player-left notice (player `+2` bit 1).
fn leave(m: &mut FakeGuest, slot: u8) {
    let players = guest_layout::view::players::array(&*m).unwrap().unwrap();
    let p = players.get_absolute(&*m, i32::from(slot)).unwrap().unwrap();
    p.set_flags(m, 2).unwrap();
}

/// The script's Juggernaut, by its global (`ty::NONE` for none).
fn holder(s: &Arc<Shared>) -> i32 {
    s.lock().running().unwrap().vm.global("juggernaut").unwrap()
}

/// The roster's role holders, a mask of slots.
fn mask(s: &Arc<Shared>) -> u16 {
    s.lock().running().unwrap().vm.ext().role_mask
}

/// Starts the script; the first round deals the role. Returns the slot it
/// went to.
fn started(s: &Arc<Shared>, m: &FakeGuest) -> u8 {
    let line = s.lock().start(m, false);
    assert!(s.lock().state().running, "{line}");
    let j = holder(s);
    assert!(j == 0 || j == 1, "the first round deals the role: {j}");
    assert_eq!(mask(s), 1 << j, "the VM holds the role of the one it dealt");
    assert!(s.lock().state().errors.is_empty());
    j as u8
}

/// No call reaches the guest for a role: the boundary's calls are the
/// authority check and the game tick.
fn assert_no_setter(s: &Arc<Shared>, m: &FakeGuest) {
    let work = s.lock().pre_tick(m).unwrap();
    let calls = drive(s, m.clone(), work, true);
    assert!(calls.iter().all(|c| c.target != points::JUGGERNAUT_ROLE_SET.base), "{calls:?}");
    assert!(s.lock().state().errors.is_empty());
}

#[test]
fn the_builtin_needs_nothing_this_host_lacks_and_runs_for_the_record_naming_it() {
    let (ir, _) = verify::load(&juggernaut().blob).unwrap();
    assert_eq!(host_refusal(&ir), None);
    let store = Local::default();
    let s = shared(&store, Box::new(no_fetch));
    let (m, _) = game();
    started(&s, &m);
    let state = s.lock().state();
    assert_eq!(state.script.as_deref(), Some("Juggernaut"));
    assert_eq!(state.source.as_deref(), Some("builtin"));
    assert_eq!(state.hash, Some(juggernaut().id.to_string()));
}

#[test]
fn the_first_round_deals_the_role_to_one_player_and_the_engine_is_not_asked() {
    let store = Local::default();
    let s = shared(&store, Box::new(no_fetch));
    let (m, datums) = game();
    let j = started(&s, &m);
    assert_no_setter(&s, &m);
    // The roster's answers are the holder's: the role's traits for the one
    // holder, nothing for the other player.
    let state = roles::network_state(&m, &s.lock()).unwrap();
    assert_eq!(state.mask, 1 << j);
    assert_eq!(roles::answer(&m, state, datums[j as usize], 3), Some(state.traits & 0b100 != 0));
    assert_eq!(roles::answer(&m, state, datums[1 - j as usize], 3), None);
}

#[test]
fn each_later_round_deals_the_role_again_to_one_player() {
    let store = Local::default();
    let s = shared(&store, Box::new(no_fetch));
    let (m, _) = game();
    started(&s, &m);
    // The last round's Juggernaut gives the role up when another takes it:
    // after every round start one player holds it, and it is the script's.
    let mut dealt = [0u32; 2];
    for _ in 0..12 {
        s.lock().round_start(&m);
        let now = holder(&s);
        assert!(now == 0 || now == 1, "{now}");
        assert_eq!(mask(&s), 1 << now, "one holder after a round start");
        dealt[now as usize] += 1;
    }
    assert!(dealt[0] > 0 && dealt[1] > 0, "the draw reaches both players: {dealt:?}");
    assert_no_setter(&s, &m);
}

#[test]
fn another_players_quit_leaves_the_juggernaut_alone() {
    let store = Local::default();
    let s = shared(&store, Box::new(no_fetch));
    let (mut m, _) = game();
    let j = started(&s, &m);
    let other = 1 - j;
    leave(&mut m, other);
    s.lock().quit(&m, other);
    s.lock().post_tick(&m, &[]);
    assert_eq!(holder(&s), i32::from(j));
    assert_eq!(mask(&s), 1 << j);
}

#[test]
fn the_juggernauts_quit_passes_the_role_at_the_next_tick() {
    let store = Local::default();
    let s = shared(&store, Box::new(no_fetch));
    let (mut m, _) = game();
    let j = started(&s, &m);
    let heir = 1 - j;
    // The engine took the leaver off the roster; the script lets the role
    // go.
    leave(&mut m, j);
    s.lock().quit(&m, j);
    assert_eq!(holder(&s), ::rules::ty::NONE);
    assert_eq!(mask(&s) & (1 << j), 0, "the leaver holds nothing");
    // `on tick` names one from those left.
    s.lock().post_tick(&m, &[]);
    assert_eq!(holder(&s), i32::from(heir));
    assert_eq!(mask(&s), 1 << heir);
    // The next boundary has no role call for the guest.
    m.put_u32(GAME_TIME + 8, TICK + 1);
    assert_no_setter(&s, &m);
}

#[test]
fn a_kill_of_the_juggernaut_moves_the_role_to_the_killer() {
    let store = Local::default();
    let s = shared(&store, Box::new(no_fetch));
    let (m, _) = game();
    let j = started(&s, &m);
    let killer = 1 - j;
    s.lock().kill(&m, j, Some(killer));
    assert_eq!(holder(&s), i32::from(killer));
    assert_eq!(mask(&s), 1 << killer);
}
