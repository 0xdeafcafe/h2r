//! The commands over a fake game: the player globals, one player on a biped, and the observer
//! results of the users; and `execute` driven as an entry (`entry::testing::run`) whose guest
//! calls are answered and recorded.

use std::sync::{Arc, Mutex};

use guest_layout::datum::layout as dl;
use guest_layout::entry::{self, Cx, EntryError, EntryFuture, GuestCall, Regs, Ret};
use guest_layout::handle::DatumHandle;
use guest_layout::memory::GuestMemory;
use guest_layout::points::{OBJECTS, PLAYERS, PLAYER_GLOBALS};
use guest_layout::testing::FakeGuest;
use guest_layout::view::objects;

use super::camouflage::{self, FADE_SECONDS, SET_ACTIVE_CAMO};
use super::teleport::{self, BROKEN_CHAIN, OBSERVER_RESULTS, OBSERVER_STRIDE, OUTSIDE_MAP, SET_POSITION};
use super::user;
use crate::cheats::{Action, Outcome};
use crate::skulls_custom::BODY_PARENT;

const PLAYERS_H: u32 = 0x0060_0000;
const OBJECTS_H: u32 = 0x0061_0000;
const PLAYER_DATA: u32 = 0x0062_0000;
const OBJECT_DATA: u32 = 0x0063_0000;
const BODY: u32 = 0x0064_0000;
const VEHICLE_BODY: u32 = 0x0064_1000;
const GLOBALS: u32 = 0x0065_0000;
const SCRATCH: u32 = 0x0066_0000;
const PLAYER: u32 = 0xe0ff_0000;
const UNIT: u32 = 0xe001_0000;
const VEHICLE: u32 = 0xe002_0001;

/// One player (datum slot 0), mapped to the user 0, on a biped that has no parent; a vehicle in
/// the second object slot; every user's camera in the map at its own point.
fn game() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(0x004e_0000, 0x1_0000);
    for a in [PLAYERS_H, OBJECTS_H, PLAYER_DATA, OBJECT_DATA, BODY, VEHICLE_BODY, GLOBALS, SCRATCH] {
        g.map(a, 0x1000);
    }
    g.put_u32(PLAYERS.base, PLAYERS_H)
        .put_u32(OBJECTS.base, OBJECTS_H)
        .put_u32(PLAYER_GLOBALS.base, GLOBALS);
    for (h, size, data, high) in [(PLAYERS_H, 0x21c, PLAYER_DATA, 1), (OBJECTS_H, 0xc, OBJECT_DATA, 2)] {
        g.put_u32(h + dl::ELEMENT_SIZE, size).put_u32(h + dl::HIGH_WATER, high).put_u32(h + dl::DATA, data);
    }
    g.put_u16(PLAYER_DATA, 0xe0ff).put_u32(PLAYER_DATA + 0x2c, UNIT);
    g.put_u16(OBJECT_DATA, 0xe001).put_u8(OBJECT_DATA + 3, objects::BIPED).put_u32(OBJECT_DATA + 8, BODY);
    g.put_u16(OBJECT_DATA + 12, 0xe002).put_u8(OBJECT_DATA + 12 + 3, objects::VEHICLE).put_u32(OBJECT_DATA + 12 + 8, VEHICLE_BODY);
    g.put_u32(BODY + BODY_PARENT, u32::MAX).put_u32(VEHICLE_BODY + BODY_PARENT, u32::MAX);
    for u in 0..4 {
        users(&mut g, u, if u == 0 { PLAYER } else { u32::MAX });
        camera(&mut g, u, [10.0 * u as f32 + 1.0, 2.0, 3.0], 0);
    }
    g
}

/// The player the user `u` maps to.
fn users(g: &mut FakeGuest, u: u32, player: u32) {
    g.put_u32(GLOBALS + 0xc + 4 * u, player);
}

/// The user `u`'s camera at `at`, in cluster `cluster` (`0xffff` outside the map).
fn camera(g: &mut FakeGuest, u: u32, at: [f32; 3], cluster: u16) {
    let r = OBSERVER_RESULTS + u * OBSERVER_STRIDE;
    for (i, c) in at.iter().enumerate() {
        g.put_f32(r + 4 * i as u32, *c);
    }
    g.put_u16(r + 0x10, cluster);
}

fn handle(raw: u32) -> DatumHandle {
    DatumHandle::from_raw(raw).unwrap()
}

#[test]
fn the_first_user_with_a_player_is_the_one_the_commands_act_for() {
    let mut g = game();
    assert_eq!(user::first_active(&g).unwrap(), Some((0, handle(PLAYER))));
    // Not the first user: the one after the unmapped ones.
    users(&mut g, 0, u32::MAX);
    users(&mut g, 2, PLAYER);
    assert_eq!(user::first_active(&g).unwrap(), Some((2, handle(PLAYER))));
    assert_eq!(user::first_unit(&g).unwrap(), Ok((2, handle(UNIT))));
    // No user, and no globals yet.
    users(&mut g, 2, u32::MAX);
    assert_eq!(user::first_active(&g).unwrap(), None);
    assert_eq!(user::first_unit(&g).unwrap(), Err(user::NO_PLAYER));
    assert_eq!(teleport::plan(&g).unwrap(), Err(user::NO_PLAYER));
    g.put_u32(PLAYER_GLOBALS.base, 0);
    assert_eq!(user::first_active(&g).unwrap(), None);
}

#[test]
fn a_player_with_no_unit_has_nothing_to_act_on() {
    let mut g = game();
    g.put_u32(PLAYER_DATA + 0x2c, u32::MAX);
    assert_eq!(user::first_unit(&g).unwrap(), Err(user::NO_UNIT));
    assert_eq!(teleport::plan(&g).unwrap(), Err(user::NO_UNIT));
}

#[test]
fn a_teleport_goes_to_the_users_camera() {
    let mut g = game();
    let t = teleport::plan(&g).unwrap().expect("a teleport");
    assert_eq!((t.object, t.limbo, t.to), (handle(UNIT), None, [1.0, 2.0, 3.0]));
    // The camera of the user the player is mapped to, not the first one's.
    users(&mut g, 0, u32::MAX);
    users(&mut g, 3, PLAYER);
    camera(&mut g, 3, [-4.5, 0.25, 100.0], 7);
    let t = teleport::plan(&g).unwrap().expect("a teleport");
    assert_eq!(t.to, [-4.5, 0.25, 100.0]);
}

#[test]
fn a_camera_outside_the_map_moves_no_one() {
    let mut g = game();
    camera(&mut g, 0, [1.0, 2.0, 3.0], 0xffff);
    assert_eq!(teleport::plan(&g).unwrap(), Err(OUTSIDE_MAP));
    // Cluster 0 is a cluster.
    camera(&mut g, 0, [1.0, 2.0, 3.0], 0);
    assert!(teleport::plan(&g).unwrap().is_ok());
}

#[test]
fn a_unit_in_a_vehicle_takes_the_vehicle_along() {
    let mut g = game();
    g.put_u32(BODY + BODY_PARENT, VEHICLE);
    let t = teleport::plan(&g).unwrap().expect("a teleport");
    assert_eq!(t.object, handle(VEHICLE));
    // A parent that is gone, or a chain that goes round, is not moved.
    g.put_u32(BODY + BODY_PARENT, 0xe009_0005);
    assert_eq!(teleport::plan(&g).unwrap(), Err(BROKEN_CHAIN));
    g.put_u32(BODY + BODY_PARENT, UNIT);
    assert_eq!(teleport::plan(&g).unwrap(), Err(BROKEN_CHAIN));
}

#[test]
fn an_object_in_limbo_is_taken_out_of_it_and_the_position_is_staged() {
    let mut g = game();
    g.put_u32(VEHICLE_BODY + 4, 0x0000_0180 | 0x10);
    g.put_u32(BODY + BODY_PARENT, VEHICLE);
    let t = teleport::plan(&g).unwrap().expect("a teleport");
    assert_eq!(t.limbo, Some(VEHICLE_BODY + 4));
    teleport::stage(&mut g, &t, SCRATCH).unwrap();
    // Only the limbo bit goes.
    assert_eq!(g.u32(VEHICLE_BODY + 4).unwrap(), 0x0000_0100 | 0x10);
    assert_eq!([0, 4, 8].map(|o| g.f32(SCRATCH + o).unwrap()), [1.0, 2.0, 3.0]);
    // Not in limbo: the flags are left as they are.
    let mut g = game();
    g.put_u32(BODY + 4, 0x0000_0100);
    let t = teleport::plan(&g).unwrap().expect("a teleport");
    assert_eq!(t.limbo, None);
    teleport::stage(&mut g, &t, SCRATCH).unwrap();
    assert_eq!(g.u32(BODY + 4).unwrap(), 0x0000_0100);
}

#[test]
fn the_move_is_the_games_set_position_on_the_staged_point() {
    let g = game();
    let t = teleport::plan(&g).unwrap().expect("a teleport");
    let c = teleport::move_call(&t, SCRATCH);
    assert_eq!(c.target, SET_POSITION);
    assert_eq!((c.eax, c.ecx, c.edx), (Some(SCRATCH), Some(0), Some(0)));
    assert_eq!(c.args, [UNIT, 0, 0]);
    assert_eq!(super::GUEST_CALLS, [SET_POSITION, SET_ACTIVE_CAMO]);
}

#[test]
fn camouflage_is_the_games_script_entry_for_the_first_users_unit() {
    let g = game();
    let (_, unit) = user::first_unit(&g).unwrap().expect("a unit");
    let c = camouflage::set(unit, true);
    assert_eq!(c.target, SET_ACTIVE_CAMO);
    assert_eq!(c.eax, Some(UNIT));
    assert_eq!(c.xmm1, Some(u128::from(FADE_SECONDS.to_bits())));
    assert_eq!(c.args, [1]);
    // The level that script entry leaves is one over the fade time: the original's quarter.
    assert_eq!(1.0 / FADE_SECONDS, 0.25);
}

#[test]
fn camouflage_off_is_the_same_entry_at_the_same_level_with_the_flag_clear() {
    let g = game();
    let (_, unit) = user::first_unit(&g).unwrap().expect("a unit");
    let (on, off) = (camouflage::set(unit, true), camouflage::set(unit, false));
    assert_eq!(off.args, [0]);
    // Only the flag differs: the unit, the fade time (so the level the unit keeps) and the target.
    assert_eq!((off.target, off.eax, off.xmm1), (on.target, on.eax, on.xmm1));
    assert_eq!(off.target, SET_ACTIVE_CAMO);
    assert_eq!(off.eax, Some(UNIT));
}

#[test]
fn camouflage_acts_for_the_user_the_player_is_mapped_to() {
    let mut g = game();
    users(&mut g, 0, u32::MAX);
    users(&mut g, 1, PLAYER);
    let (user, unit) = user::first_unit(&g).unwrap().expect("a unit");
    assert_eq!(user, 1);
    assert_eq!(camouflage::set(unit, false).eax, Some(UNIT));
    // A player with no unit has nothing to switch.
    g.put_u32(PLAYER_DATA + 0x2c, u32::MAX);
    assert_eq!(user::first_unit(&g).unwrap(), Err(user::NO_UNIT));
}

/// What `execute` did on a game: its outcome, every guest call it made, and the game after.
struct Executed {
    outcome: Outcome,
    calls: Vec<GuestCall>,
    guest: FakeGuest,
    /// At the guest call, the staged point and the flags word at `watch`.
    seen: Vec<([f32; 3], u32)>,
}

/// Runs `execute(action)` as an entry on `g`, with `SCRATCH` as its scratch; the callee answers
/// with no registers, and notes what the game looked like when it was called (the staged point at
/// `SCRATCH` and the flags word at `watch`).
fn executed(g: FakeGuest, action: Action, watch: u32) -> Executed {
    let out = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&out);
    let f = move |cx: Cx| -> EntryFuture {
        let slot = Arc::clone(&slot);
        Box::pin(async move {
            let outcome = super::execute(&cx, action, SCRATCH).await?;
            *slot.lock().unwrap() = Some(outcome);
            Ok::<Ret, EntryError>(Ret::new(0, 0))
        })
    };
    let mut seen = Vec::new();
    let run = entry::testing::run(&f, g, Regs::default(), |_, m| {
        seen.push(([0, 4, 8].map(|o| m.f32(SCRATCH + o).unwrap()), m.u32(watch).unwrap()));
        Regs::default()
    });
    assert_eq!(run.result, Ok(Ret::new(0, 0)), "the entry finishes");
    let outcome = out.lock().unwrap().take().expect("execute answered");
    Executed { outcome, calls: run.calls, guest: run.guest, seen }
}

fn nothing(why: &str) -> Outcome {
    Outcome::nothing(why)
}

#[test]
fn active_camouflage_is_one_call_to_the_script_entry_on_the_users_unit() {
    let r = executed(game(), Action::ActiveCamouflage, BODY + 4);
    assert_eq!(r.outcome, Outcome::Done);
    let want = GuestCall::new(SET_ACTIVE_CAMO).eax(UNIT).xmm1(u128::from(FADE_SECONDS.to_bits())).args([1]);
    assert_eq!(r.calls, [want]);
}

#[test]
fn disabling_camouflage_is_the_same_call_with_the_flag_clear() {
    let r = executed(game(), Action::DisableCamouflage, BODY + 4);
    assert_eq!(r.outcome, Outcome::Done);
    let want = GuestCall::new(SET_ACTIVE_CAMO).eax(UNIT).xmm1(u128::from(FADE_SECONDS.to_bits())).args([0]);
    assert_eq!(r.calls, [want]);
}

#[test]
fn camouflage_is_asked_of_the_unit_of_the_user_the_player_is_mapped_to() {
    let mut g = game();
    users(&mut g, 0, u32::MAX);
    users(&mut g, 3, PLAYER);
    let r = executed(g, Action::ActiveCamouflage, BODY + 4);
    assert_eq!(r.outcome, Outcome::Done);
    assert_eq!(r.calls.len(), 1);
    assert_eq!(r.calls[0].eax, Some(UNIT));
}

#[test]
fn camouflage_with_no_player_or_no_unit_makes_no_call_and_says_why() {
    for action in [Action::ActiveCamouflage, Action::DisableCamouflage] {
        let mut g = game();
        users(&mut g, 0, u32::MAX);
        let r = executed(g, action, BODY + 4);
        assert_eq!(r.outcome, nothing(user::NO_PLAYER));
        assert!(r.calls.is_empty());

        let mut g = game();
        g.put_u32(PLAYER_DATA + 0x2c, u32::MAX);
        let r = executed(g, action, BODY + 4);
        assert_eq!(r.outcome, nothing(user::NO_UNIT));
        assert!(r.calls.is_empty());
    }
}

#[test]
fn a_teleport_stages_the_cameras_point_and_calls_set_position_on_the_unit() {
    let r = executed(game(), Action::TeleportToCamera, BODY + 4);
    assert_eq!(r.outcome, Outcome::Done);
    let want = GuestCall::new(SET_POSITION).eax(SCRATCH).ecx(0).edx(0).args([UNIT, 0, 0]);
    assert_eq!(r.calls, [want]);
    // The point was in the scratch when the game was called.
    assert_eq!(r.seen, [([1.0, 2.0, 3.0], 0)]);
}

#[test]
fn a_teleport_takes_the_vehicle_along_out_of_limbo_before_the_call() {
    let mut g = game();
    g.put_u32(BODY + BODY_PARENT, VEHICLE);
    g.put_u32(VEHICLE_BODY + 4, 0x0000_0180 | 0x10);
    let r = executed(g, Action::TeleportToCamera, VEHICLE_BODY + 4);
    assert_eq!(r.outcome, Outcome::Done);
    let want = GuestCall::new(SET_POSITION).eax(SCRATCH).ecx(0).edx(0).args([VEHICLE, 0, 0]);
    assert_eq!(r.calls, [want]);
    // Out of limbo, and nothing else of the flags touched, by the time the game moves it.
    assert_eq!(r.seen, [([1.0, 2.0, 3.0], 0x0000_0100 | 0x10)]);
    assert_eq!(r.guest.u32(VEHICLE_BODY + 4).unwrap(), 0x0000_0100 | 0x10);
}

#[test]
fn a_teleport_goes_to_the_camera_of_the_user_the_player_is_mapped_to() {
    let mut g = game();
    users(&mut g, 0, u32::MAX);
    users(&mut g, 2, PLAYER);
    camera(&mut g, 2, [-4.5, 0.25, 100.0], 7);
    let r = executed(g, Action::TeleportToCamera, BODY + 4);
    assert_eq!(r.outcome, Outcome::Done);
    assert_eq!(r.seen, [([-4.5, 0.25, 100.0], 0)]);
}

#[test]
fn a_teleport_that_cannot_move_anyone_makes_no_call_and_says_why() {
    // Outside the map: nothing is staged, and a unit in limbo stays there.
    let mut g = game();
    camera(&mut g, 0, [1.0, 2.0, 3.0], 0xffff);
    g.put_u32(BODY + 4, 0x80);
    let r = executed(g, Action::TeleportToCamera, BODY + 4);
    assert_eq!(r.outcome, nothing(teleport::OUTSIDE_MAP));
    assert!(r.calls.is_empty());
    assert_eq!(r.guest.u32(BODY + 4).unwrap(), 0x80);
    assert_eq!([0, 4, 8].map(|o| r.guest.f32(SCRATCH + o).unwrap()), [0.0; 3]);

    let mut g = game();
    users(&mut g, 0, u32::MAX);
    let r = executed(g, Action::TeleportToCamera, BODY + 4);
    assert_eq!(r.outcome, nothing(user::NO_PLAYER));
    assert!(r.calls.is_empty());

    let mut g = game();
    g.put_u32(PLAYER_DATA + 0x2c, u32::MAX);
    let r = executed(g, Action::TeleportToCamera, BODY + 4);
    assert_eq!(r.outcome, nothing(user::NO_UNIT));
    assert!(r.calls.is_empty());

    let mut g = game();
    g.put_u32(BODY + BODY_PARENT, UNIT);
    let r = executed(g, Action::TeleportToCamera, BODY + 4);
    assert_eq!(r.outcome, nothing(teleport::BROKEN_CHAIN));
    assert!(r.calls.is_empty());
}

#[test]
fn the_drops_are_not_this_modules_and_make_no_call() {
    for action in [Action::AllWeapons, Action::AllVehicles, Action::AllPowerups] {
        let r = executed(game(), action, BODY + 4);
        assert!(matches!(r.outcome, Outcome::Nothing(_)));
        assert!(r.calls.is_empty());
    }
}
