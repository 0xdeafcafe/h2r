//! Exercise the RPC handlers, the guarded guest calls and the next tick's
//! replies together. The fake game only supplies the effects of the callees.
use super::*;
use crate::sim::{calls, possess::abilities::CAMO, state};
use agent_proto::possess as wire;
use guest_layout::{
    Datum, DatumHandle, Object as GuestObject, Unit, actor::Actor, global, view::objects,
};

const ELITE: u32 = 0x8022_0000;

/// A spawned actor with no scenario name or replication entity.
fn elite() -> (Game, u32, u32, u32) {
    let (mut game, _, _) = reload_fixture();
    let m = &mut game.g;
    let player = state::player_handle(m, 0).unwrap();
    let own = state::unit_handle(m, 0).unwrap();
    let body = GuestObject::at(UNIT_BODY);
    body.set(m, GuestObject::PARENT, Datum::NONE).unwrap();
    body.as_unit().set(m, Unit::PLAYER, Datum(player)).unwrap();
    body.as_unit().set(m, Unit::ACTOR, Datum::NONE).unwrap();

    let actors = fake::datums::<Actor>(m, 0x8150_0000, 4);
    m.put_u32(global::ACTORS.base, actors.array.addr);
    let (id, actor) = fake::push(m, &actors);
    let pool = objects::array(m).unwrap().unwrap();
    let (handle, header) = fake::push(m, &pool);
    actor.set_unit(m, Some(handle)).unwrap();
    actor.set_team(m, 2).unwrap();
    header.set_body(m, ELITE).unwrap();
    m.map(ELITE, Unit::SIZE);
    let body = GuestObject::at(ELITE);
    body.set(m, GuestObject::DEFINITION, Datum(ELITE_TAG))
        .unwrap();
    body.set(m, GuestObject::HEALTH, 1.0).unwrap();
    body.set(m, GuestObject::PARENT, Datum::NONE).unwrap();
    body.set(m, GuestObject::ENTITY, u32::MAX).unwrap();
    body.set(m, GuestObject::POSITION, [3.0, 4.0, 0.0]).unwrap();
    let unit = body.as_unit();
    unit.set(m, Unit::ACTOR, Datum(id.raw())).unwrap();
    unit.set(m, Unit::PLAYER, Datum::NONE).unwrap();
    unit.set(m, Unit::TEAM, 2).unwrap();
    (game, own, handle.raw(), id.raw())
}

/// The protocol stamps each response with its own simulation boundary.
/// Compare the domain payload independently across ticks.
fn payload(mut result: Value) -> Value {
    let at = result.as_object_mut().unwrap().remove("at").expect("missing tick stamp");
    assert_eq!(at["boundary"], "tick");
    assert!(at["tick"].is_u64());
    result
}

/// Complete a queued handoff, updating both the player and unit records.
fn handoff(h: &Harness, g: &mut Game, q: &calls::Shared, to: u32) -> Value {
    let player = state::player_handle(&g.g, 0).unwrap();
    let from = state::unit_handle(&g.g, 0).unwrap();
    let calls = drive_edit_tick(g, q, |c, m| {
        if c.target == calls::addr::PLAYER_SET_UNIT {
            assert_eq!(c.args, [player]);
            assert_eq!(c.ebx, Some(to));
            let record = state::player(m, 0).unwrap();
            record.set_unit(m, Some(DatumHandle(to))).unwrap();
            for (handle, owner) in [(from, Datum::NONE), (to, Datum(player))] {
                let (_, b) = objects::get(m, DatumHandle(handle)).unwrap().unwrap();
                GuestObject::at(b.addr)
                    .as_unit()
                    .set(m, Unit::PLAYER, owner)
                    .unwrap();
            }
        }
        Default::default()
    });
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(state::unit_handle(&g.g, 0).unwrap(), to);
    h.agent.on_tick(g);
    let reply = h.reply();
    assert!(reply["error"].is_null(), "{reply}");
    payload(reply["result"].clone())
}

#[test]
fn spawned_elite_can_be_possessed_cloaked_and_released() {
    let (h, q) = with_calls();
    let (mut g, own, unit, actor) = elite();
    let id = format!("{unit:08x}");
    let before = payload(h.ok(&mut g, wire::TARGETS, json!({})));
    assert_eq!(before["targets"].as_array().unwrap().len(), 1);
    let target = &before["targets"][0];
    assert_eq!(target["unit"], id);
    assert_eq!(target["name"], "elite");
    assert_eq!(target["team"], 2);
    assert_eq!(target["distance"], 5.0);
    assert_eq!(target["abilities"][0]["id"], "cloak");
    assert!(before["possessed"].is_null());
    assert_eq!(before["abilities"], json!([]));

    h.deferred(&mut g, wire::POSSESS, json!({"unit": id}));
    let held = handoff(&h, &mut g, &q, unit);
    assert_eq!(
        held,
        json!({
            "player": "player.0", "own": format!("{own:08x}"), "unit": id, "actor": format!("{actor:08x}")
        })
    );
    for (power, on, next) in [("cloak", 1u32, "uncloak"), ("uncloak", 0, "cloak")] {
        let status = h.ok(&mut g, wire::TARGETS, json!({}));
        assert_eq!(status["possessed"], held);
        assert_eq!(status["targets"], json!([]));
        assert_eq!(status["abilities"][0]["id"], power);
        h.deferred(&mut g, wire::ABILITY, json!({"unit": id, "id": power}));
        let calls = drive_edit_tick(&mut g, &q, |c, m| {
            if c.target == CAMO {
                assert_eq!(c.eax, Some(unit));
                assert_eq!(c.xmm1, Some(u128::from(0.4f32.to_bits())));
                assert_eq!(c.args, [on]);
                GuestObject::at(ELITE)
                    .as_unit()
                    .set(m, Unit::FLAGS, on << 3)
                    .unwrap();
            }
            Default::default()
        });
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert_eq!(calls[0].target, CAMO);
        h.agent.on_tick(&mut g);
        assert_eq!(payload(h.reply()["result"].clone()), json!({"unit": id, "id": power}));
        assert_eq!(
            h.ok(&mut g, wire::TARGETS, json!({}))["abilities"][0]["id"],
            next
        );
    }
    h.deferred(&mut g, wire::RELEASE, json!({}));
    let released = handoff(&h, &mut g, &q, own);
    assert_eq!(
        released,
        json!({"player":"player.0", "unit":format!("{own:08x}"), "released":id})
    );
    assert_eq!(payload(h.ok(&mut g, wire::TARGETS, json!({}))), before);
}

#[test]
fn stale_or_unavailable_abilities_never_call_the_game() {
    let (h, q) = with_calls();
    let (mut g, own, unit, _) = elite();
    let id = format!("{unit:08x}");
    h.deferred(&mut g, wire::POSSESS, json!({"unit": id}));
    handoff(&h, &mut g, &q, unit);
    let stale = h.err(
        &mut g,
        wire::ABILITY,
        json!({"unit": format!("{own:08x}"), "id":"cloak"}),
    );
    assert_eq!(stale["code"], code::INVALID_REQUEST);
    let invalid = h.err(&mut g, wire::ABILITY, json!({"unit": id, "id":"berserk"}));
    assert_eq!(invalid["code"], code::INVALID_PARAMS);
    assert!(calls::lock(&q).drain().is_empty());

    // Camouflage changed after admission and before the simulation tick.
    h.deferred(&mut g, wire::ABILITY, json!({"unit": id, "id":"cloak"}));
    GuestObject::at(ELITE)
        .as_unit()
        .set(&mut g.g, Unit::FLAGS, 1 << 3)
        .unwrap();
    let calls = drive_edit_tick(&mut g, &q, |_, _| Default::default());
    assert_eq!(calls.len(), 1, "only the tick may run");
    h.agent.on_tick(&mut g);
    assert_eq!(h.reply()["error"]["code"], code::INVALID_REQUEST);
    assert_eq!(state::unit_handle(&g.g, 0).unwrap(), unit);
    h.deferred(&mut g, wire::RELEASE, json!({}));
    handoff(&h, &mut g, &q, own);
}

#[test]
fn possession_refuses_an_actor_replaced_before_the_handoff() {
    let (h, q) = with_calls();
    let (mut g, own, unit, actor) = elite();
    h.deferred(&mut g, wire::POSSESS, json!({"unit":format!("{unit:08x}")}));
    // Same object and slot, different actor salt.
    GuestObject::at(ELITE)
        .as_unit()
        .set(&mut g.g, Unit::ACTOR, Datum(actor ^ 0x0001_0000))
        .unwrap();
    let calls = drive_edit_tick(&mut g, &q, |_, _| Default::default());
    assert_eq!(calls.len(), 1, "only the tick may run");
    h.agent.on_tick(&mut g);
    assert_eq!(h.reply()["error"]["code"], code::INVALID_REQUEST);
    assert_eq!(state::unit_handle(&g.g, 0).unwrap(), own);
    let status = h.ok(&mut g, wire::TARGETS, json!({}));
    assert!(status["possessed"].is_null());
    assert_eq!(status["targets"], json!([]));
}

#[test]
fn possession_never_redirects_a_remote_player() {
    let (h, q) = with_calls();
    let (mut g, own, unit, _) = elite();
    let player = state::player(&g.g, 0).unwrap();
    player.set_local_user(&mut g.g, -1).unwrap();
    let reply = h.err(&mut g, wire::POSSESS, json!({"unit":format!("{unit:08x}")}));
    assert_eq!(reply["code"], code::INVALID_REQUEST);
    assert!(calls::lock(&q).drain().is_empty());
    assert_eq!(state::unit_handle(&g.g, 0).unwrap(), own);
}
