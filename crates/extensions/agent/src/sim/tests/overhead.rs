//! `profile.view`: the player overhead with the watcher's cheats, and back.

use std::collections::BTreeMap;

use super::*;
use crate::Access;
use crate::sim::overhead;

/// The game crate's cheats as host methods: the values, and every set.
#[derive(Clone, Default)]
struct Cheats {
    on: Arc<Mutex<BTreeMap<String, Value>>>,
    sets: Arc<Mutex<Vec<Value>>>,
}

impl Cheats {
    fn install(&self, agent: &Agent) {
        let on = Arc::clone(&self.on);
        agent.add_method("cheat.list", Access::Read, move |_| {
            let cheats: Vec<Value> = on
                .lock()
                .unwrap()
                .iter()
                .map(|(n, v)| json!({"name": n, "value": v}))
                .collect();
            Ok(json!({ "cheats": cheats }))
        });
        let (on, sets) = (Arc::clone(&self.on), Arc::clone(&self.sets));
        agent.add_method("cheat.set", Access::Act, move |p| {
            sets.lock().unwrap().push(p.clone());
            let name = p["name"].as_str().unwrap().to_owned();
            on.lock().unwrap().insert(name, p["value"].clone());
            Ok(json!({}))
        });
    }

    fn value(&self, name: &str) -> Value {
        self.on.lock().unwrap().get(name).cloned().unwrap_or(Value::Null)
    }
}

/// The renderer's `render.toggle` with the one toggle `profile.view`
/// switches: the first-person model, on.
fn first_person_toggle(agent: &Agent) -> Arc<Mutex<bool>> {
    let on = Arc::new(Mutex::new(true));
    let o = Arc::clone(&on);
    agent.add_method("render.toggle", Access::Act, move |p| {
        assert_eq!(p["name"], overhead::FIRST_PERSON, "{p}");
        let mut on = o.lock().unwrap();
        if let Some(v) = p.get("on") {
            *on = v.as_bool().unwrap_or(true);
        }
        Ok(json!({"name": overhead::FIRST_PERSON, "on": *on}))
    });
    on
}

fn actor(i: u32, pos: [f64; 3]) -> Object {
    Object {
        id: format!("actor.{i:08x}"),
        kind: Kind::Actor,
        pos: Some(pos),
        ..Default::default()
    }
}

/// Player 0 standing at (5, 6, 7); a fight of three actors around
/// (100, 0, 10) and a pair far off.
fn fight_game() -> Game {
    let mut g = standing_game();
    g.objects.extend([
        actor(1, [98.0, 0.0, 10.0]),
        actor(2, [102.0, 0.0, 10.0]),
        actor(3, [100.0, 6.0, 13.0]),
        actor(4, [-300.0, 0.0, 0.0]),
        actor(5, [-310.0, 0.0, 0.0]),
    ]);
    g
}

fn teleport(calls: &[super::super::calls::Call]) -> ([f32; 3], [f32; 3]) {
    let super::super::calls::Call::Teleport {
        pos: Some(pos),
        facing: Some(f),
        ..
    } = calls[0].clone()
    else {
        panic!("{calls:?}");
    };
    (pos, f)
}

#[test]
fn the_fight_is_the_densest_group_of_actors() {
    let actors = [
        [98.0, 0.0, 10.0],
        [102.0, 0.0, 10.0],
        [100.0, 6.0, 13.0],
        [-300.0, 0.0, 0.0],
        [-310.0, 0.0, 0.0],
    ];
    let f = overhead::fight(&actors, 30.0, None).unwrap();
    assert_eq!(f.actors, 3);
    assert_eq!(f.of, 5);
    assert_eq!(f.centroid, [100.0, 2.0, 11.0]);
    // The farthest, level: the third, 4 from the centroid.
    assert_eq!(f.spread, 4.0);
    // Two groups of two: the one nearer the player.
    let pairs = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [500.0, 0.0, 0.0], [502.0, 0.0, 0.0]];
    let f = overhead::fight(&pairs, 30.0, Some([480.0, 0.0, 0.0])).unwrap();
    assert_eq!(f.centroid, [501.0, 0.0, 0.0]);
    let f = overhead::fight(&pairs, 30.0, Some([-20.0, 0.0, 0.0])).unwrap();
    assert_eq!(f.centroid, [1.0, 0.0, 0.0]);
    assert_eq!(overhead::fight(&[], 30.0, None), None);
}

#[test]
fn the_maps_bounds_are_the_active_bsps() {
    let mut g = FakeGuest::new();
    let sbsp = 0x9000_0000;
    g.put_u32(overhead::ACTIVE_STRUCTURE, sbsp);
    for (i, v) in [-100.0f32, 300.0, -50.0, 150.0, -20.0, 80.0].iter().enumerate() {
        g.put_f32(sbsp + overhead::SBSP_WORLD_BOUNDS + 4 * i as u32, *v);
    }
    assert_eq!(
        overhead::bsp_bounds(&g),
        Some(([-100.0, -50.0, -20.0], [300.0, 150.0, 80.0]))
    );
    // Nothing active, or bounds that are not a box.
    g.put_u32(overhead::ACTIVE_STRUCTURE, 0);
    assert_eq!(overhead::bsp_bounds(&g), None);
    g.put_u32(overhead::ACTIVE_STRUCTURE, sbsp);
    g.put_f32(sbsp + overhead::SBSP_WORLD_BOUNDS + 4, -200.0);
    assert_eq!(overhead::bsp_bounds(&g), None);
}

#[test]
fn profile_view_puts_the_player_over_the_fight_with_the_watchers_cheats_and_back() {
    let (h, q) = with_calls();
    let cheats = Cheats::default();
    cheats.on.lock().unwrap().insert("god".into(), json!(true));
    cheats.on.lock().unwrap().insert("noclip".into(), json!(false));
    cheats.install(&h.agent);
    let first_person = first_person_toggle(&h.agent);
    let mut game = fight_game();
    let handle = super::super::state::player_handle(&game.g, 0).unwrap();
    h.deferred(&mut game, method::PROFILE_VIEW, json!({}));
    // Every cheat a watcher needs, on, before the teleport.
    for name in overhead::CHEATS {
        assert_eq!(cheats.value(name), json!(true), "{name}");
    }
    assert!(!*first_person.lock().unwrap(), "the first-person model hidden");
    let calls = the_game_makes(&q, |_| Ok(json!({"pos": [100.0, 2.0, 41.0]})));
    let super::super::calls::Call::Teleport { player, .. } = calls[0].clone() else {
        panic!("{calls:?}");
    };
    assert_eq!(player, handle);
    let (pos, facing) = teleport(&calls);
    // Thirty above the fight's centroid (its spread is small), facing down.
    assert_eq!(pos, [100.0, 2.0, 41.0]);
    assert!(facing[2] < -0.999 && facing[0] > 0.0, "{facing:?}");
    h.agent.on_tick(&mut game);
    let r = h.reply();
    assert!(r["error"].is_null(), "{r}");
    let r = &r["result"];
    assert_eq!(r["over"], "fight");
    assert_eq!(r["fight"]["actors"], 3);
    assert_eq!(r["fight"]["of"], 5);
    assert_eq!(r["camera"], json!([100.0, 2.0, 41.0]));
    assert_eq!(r["teleport"]["pos"], json!([100.0, 2.0, 41.0]));
    assert_eq!(
        r["repeat"],
        json!({"pos": [100.0, 2.0, 11.0], "height": 30.0, "yaw": 0.0, "pitch": -89.0})
    );
    assert_eq!(r["cheats"]["noclip"], true);
    assert_eq!(r["was"]["god"], true);
    assert_eq!(r["was"]["noclip"], false);
    assert_eq!(r["was"]["hidden"], false, "a cheat the list lacks was off");
    assert_eq!(r["cheats"]["pass.first_person"], false);
    assert_eq!(r["was"]["pass.first_person"], true);
    // The repeat puts a later run in the same pose.
    let repeat = r["repeat"].clone();
    h.deferred(&mut game, method::PROFILE_VIEW, repeat);
    let (again, _) = teleport(&the_game_makes(&q, |_| Ok(json!({}))));
    assert_eq!(again, pos);
    h.agent.on_tick(&mut game);
    let r = h.reply();
    assert_eq!(r["result"]["over"], "pos", "{r}");
    assert_eq!(r["result"]["was"]["pass.first_person"], true, "the first's record: {r}");
    // Off: the cheats as they were before the first, the player back.
    h.deferred(&mut game, method::PROFILE_VIEW, json!({"off": true}));
    assert_eq!(cheats.value("god"), json!(true));
    for name in ["noclip", "fly", "hidden", "hide_hud"] {
        assert_eq!(cheats.value(name), json!(false), "{name}");
    }
    assert!(*first_person.lock().unwrap(), "the first-person model back");
    let (back, facing) = teleport(&the_game_makes(&q, |_| Ok(json!({}))));
    assert_eq!(back, [5.0, 6.0, 7.0]);
    assert!((facing[1] - 1.0).abs() < 1e-6, "faced as before: {facing:?}");
    h.agent.on_tick(&mut game);
    let r = h.reply();
    assert_eq!(r["result"]["off"], true, "{r}");
    let e = h.err(&mut game, method::PROFILE_VIEW, json!({"off": true}));
    assert_eq!(e["code"], code::GONE, "{e}");
}

#[test]
fn profile_view_over_the_map_looks_down_from_under_the_bsps_top() {
    let (h, q) = with_calls();
    Cheats::default().install(&h.agent);
    let mut game = standing_game();
    let sbsp = 0x9000_0000;
    game.g.put_u32(overhead::ACTIVE_STRUCTURE, sbsp);
    for (i, v) in [-100.0f32, 300.0, -50.0, 150.0, -20.0, 80.0].iter().enumerate() {
        game.g.put_f32(sbsp + overhead::SBSP_WORLD_BOUNDS + 4 * i as u32, *v);
    }
    h.deferred(&mut game, method::PROFILE_VIEW, json!({"over": "map", "yaw": 90.0}));
    let (pos, facing) = teleport(&the_game_makes(&q, |_| Ok(json!({}))));
    assert_eq!(pos, [100.0, 50.0, 80.0 - overhead::MAP_CEILING as f32]);
    assert!(facing[2] < -0.999 && facing[1] > 0.0, "{facing:?}");
    h.agent.on_tick(&mut game);
    let r = h.reply();
    assert_eq!(r["result"]["bounds"]["max"], json!([300.0, 150.0, 80.0]), "{r}");
    assert_eq!(r["result"]["height"], json!(98.0));
    // No renderer here: no first-person toggle to switch.
    assert!(r["result"]["cheats"].get("pass.first_person").is_none(), "{r}");
}

#[test]
fn profile_view_refuses_what_it_cannot_do() {
    let (h, q) = with_calls();
    let mut game = standing_game();
    // No cheats here.
    let e = h.err(&mut game, method::PROFILE_VIEW, json!({"pos": [0.0, 0.0, 0.0]}));
    assert_eq!(e["code"], code::UNAVAILABLE, "{e}");
    Cheats::default().install(&h.agent);
    // No actors to look down on.
    let e = h.err(&mut game, method::PROFILE_VIEW, json!({"over": "fight"}));
    assert_eq!(e["code"], code::GONE, "{e}");
    // No BSP bounds.
    let e = h.err(&mut game, method::PROFILE_VIEW, json!({"over": "map"}));
    assert_eq!(e["code"], code::UNAVAILABLE, "{e}");
    for bad in [
        json!({"over": "map", "pos": [0.0, 0.0, 0.0]}),
        json!({"height": -1.0, "pos": [0.0, 0.0, 0.0]}),
        json!({"over": "sky"}),
        json!({"radius": 0.0}),
    ] {
        let e = h.err(&mut game, method::PROFILE_VIEW, bad.clone());
        assert_eq!(e["code"], code::INVALID_PARAMS, "{bad}: {e}");
    }
    // A co-op session refuses it, as sim.state.set.
    *h.kind.lock().unwrap() = SessionKind::CoopHost;
    let e = h.err(&mut game, method::PROFILE_VIEW, json!({"pos": [0.0, 0.0, 0.0]}));
    assert_eq!(e["code"], code::INVALID_REQUEST, "{e}");
    assert!(!super::super::calls::lock(&q).has_pending(), "nothing queued");
}
