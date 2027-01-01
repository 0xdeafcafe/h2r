//! Bump possession in the live host ([`BipedCalls::contact_bumped`]): under the tick's cheats, the
//! bump of a biped whose player pushes a unit no player holds asks for `14cad0` with the unit in
//! `ebx` and the player on the stack; anything else returns at once and calls nothing. The host's
//! table is in memory and clean, so the call is seen where the entry would make it; the contact's
//! counter, set after the call when the table comes back, needs the guest's objects array and is
//! not reached here.

use std::sync::Mutex;

use guest_layout::Datum;
use guest_layout::entry::{Cx, EntryFuture, Regs, Ret, Step, poll};
use sim_game::cheats::{Cheats, TickScope};
use sim_objects::{ObjectRecord, UnitPart};

use super::{BipedCalls, NONE, PLAYER_SET_UNIT_INDEX};
use crate::object_writes::UpdateObjects;

const PLAYER: u32 = 0xe001_0003;
const BIPED: u8 = 0;
const VEHICLE: u8 = 1;
const WEAPON: u8 = 2;
const ON: Cheats = Cheats { bump_possession: true, ..Cheats::OFF };

fn unit(kind: u8, player: u32) -> ObjectRecord {
    let mut r = ObjectRecord::with_core(0, kind, 0x500);
    r.set_unit_field(UnitPart::PLAYER, Datum(player));
    r
}

/// Runs the bump of a biped held by `bumper` against `contact` (its type and player; `None` for a
/// handle no object holds) under `cheats`, and answers what the host did first and the contact.
fn bump(cheats: Cheats, bumper: u32, contact: Option<(u8, u32)>) -> (Step, u32) {
    let cx = Cx::new(Mutex::new(runtime::guest::Guest::new()), Regs::default());
    let mut table = UpdateObjects::empty();
    let object = table.alloc(unit(BIPED, bumper)).expect("room").raw();
    let contact = match contact {
        Some((kind, player)) => table.alloc(unit(kind, player)).expect("room").raw(),
        None => 0xe0ff_0042,
    };
    table.clear_dirty();
    let mut host = BipedCalls { cx: cx.clone(), top: 0, held: 0, table, object, stores: None, solid: false, gathered: Vec::new() };
    let _scope = TickScope::enter(cheats);
    let mut body: EntryFuture = Box::pin(async move {
        use sim_objects::biped::BipedHost;
        host.contact_bumped(object, contact, 0xfa).await;
        Ok(Ret::new(0, 0))
    });
    (poll(&mut body, &cx), contact)
}

fn nothing(step: Step, what: &str) {
    assert!(matches!(step, Step::Done(Ok(_))), "{what}: {step:?}");
}

#[test]
fn a_player_bumping_a_unit_no_player_holds_takes_it() {
    for kind in [BIPED, VEHICLE] {
        let (step, contact) = bump(ON, PLAYER, Some((kind, NONE)));
        let Step::Call(c) = step else { panic!("type {kind}: {step:?}") };
        assert_eq!(c.target, PLAYER_SET_UNIT_INDEX, "type {kind}");
        assert_eq!(c.ebx, Some(contact), "type {kind}: the unit in ebx");
        assert_eq!(c.args, [PLAYER], "type {kind}: the player on the stack");
    }
}

#[test]
fn with_the_cheat_off_the_bump_is_retails() {
    nothing(bump(Cheats::OFF, PLAYER, Some((BIPED, NONE))).0, "no cheats");
    let others = Cheats { jetpack: true, medusa: true, ..Cheats::OFF };
    nothing(bump(others, PLAYER, Some((BIPED, NONE))).0, "other cheats");
}

#[test]
fn only_a_players_biped_and_a_unit_no_player_holds() {
    nothing(bump(ON, NONE, Some((BIPED, NONE))).0, "an actor's biped has no player to give it to");
    nothing(bump(ON, PLAYER, Some((BIPED, 0xe001_0004))).0, "a unit another player holds");
    nothing(bump(ON, PLAYER, Some((WEAPON, NONE))).0, "not a unit");
    nothing(bump(ON, PLAYER, None).0, "no such object");
}

#[test]
fn the_call_is_declared_for_the_lift() {
    assert!(super::CALLS.contains(&PLAYER_SET_UNIT_INDEX));
}
