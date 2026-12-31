//! The own game in Forge (docs/apps/studio/game-view.md, "Forge in the own
//! game"): `h2 play --editor --forge` on the open map, opening with the
//! open Forge document when it is a variant of that map
//! (`--map-variant`), and the document's place, move and delete edits sent
//! to it as `forge.propose`. Each answer asks `forge.things` again, and
//! the Forge document window lists what it says
//! (`app::forge_variants::LiveThings`).

use std::time::{Duration, Instant};

use agent_proto::forge::{Tool, method};
use serde_json::{Value, json};

use super::link::Purpose;
use super::{Play, launch};
use crate::app::App;
use crate::app::game_setup::variant_doc;
use forge::files::play_base;

impl Play {
    /// The own game, in editor mode and in Forge, on the open map: the
    /// start `game.start {forge: true}` and the Game panel's Forge entry
    /// ask for. It replaces a game this editor started before.
    pub(super) fn start_own_forge(&mut self, app: &mut App) -> Result<(), String> {
        app.read_play_package();
        let setup = super::setup::for_start(app, true)?;
        app.forge_mode.starting = true;
        let launch = self.prepare_with_copy(app, None, None, None, None, Some(setup));
        app.forge_mode.starting = false;
        let mut launch = launch?;
        launch.forge = true;
        launch.map_variant_file = map_variant_file(app, &launch.level)?;
        if let Some(dir) = &launch.map_dir {
            // The game plays an edited copy, whose own hash no variant names.
            let copy = launch::launch_copy(dir, &launch.level);
            let map = copy.file_stem().and_then(|s| s.to_str()).unwrap_or(&launch.level).to_owned();
            let base = forge_doc::MapRef { map, sha256: variant_doc::base_hash(app)? };
            play_base::write(dir, &base).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        self.run_launch(app, launch)?;
        Ok(())
    }

    /// Whether the link is on the own game, where Forge edits go.
    fn on_own_game(&self, app: &mut App) -> bool {
        if self.endpoint().is_some() && self.endpoint() == self.child_endpoint.as_ref() {
            return true;
        }
        app.error("Forge: the session is not a game ick launched (game.start {forge: true} starts one)");
        false
    }

    /// [`pair::Request::ForgePropose`]: one document edit for the own game.
    pub(super) fn forge_propose(&mut self, app: &mut App, params: Value) {
        if self.on_own_game(app) {
            self.call(method::PROPOSE, params, Purpose::Forge);
        }
    }

    pub(super) fn forge_tool(&self, app: &mut App, tool: Tool) {
        if self.on_own_game(app) {
            if let Err(why) = self.require_method(method::TOOL) {
                app.error(why);
                return;
            }
            self.call(method::TOOL, json!({ "tool": tool }), Purpose::ForgeTool);
        }
    }

    pub(super) fn forge_tool_answer(&self, app: &mut App, method: &str, result: Result<Value, agent_proto::RpcError>) {
        match result {
            Ok(reply) => {
                let refused = reply.get("draft_refused").and_then(Value::as_str);
                if let Some(why) = refused.filter(|why| app.forge_variants.live.refused.as_deref() != Some(why)) {
                    app.error(format!("Forge opened without your map variant: {why}"));
                    app.forge_variants.live.refused = Some(why.to_owned());
                }
                app.forge_variants.live.tool = reply.get("tool")
                    .and_then(|tool| serde_json::from_value::<Tool>(tool.clone()).ok());
            }
            Err(error) if method == method::TOOL => app.error(error.message),
            Err(_) => app.forge_variants.live.tool = None,
        }
    }

    /// [`pair::Request::ForgeThings`]: the own game's things again.
    pub(super) fn forge_things(&mut self, app: &mut App) {
        if self.on_own_game(app) {
            self.call(method::THINGS, Value::Null, Purpose::ForgeThings);
            // The pool the budget readout counts against.
            self.call(method::CAPACITY, Value::Null, Purpose::ForgeCapacity);
        }
    }

    pub(super) fn forge_capacity_answer(
        &mut self,
        app: &mut App,
        result: Result<Value, agent_proto::RpcError>,
    ) {
        if let Ok(reply) = result {
            let pool = &reply["object_pool"];
            if let (Some(used), Some(limit)) = (pool["used"].as_u64(), pool["limit"].as_u64()) {
                app.forge_variants.live.pool = Some((used as u32, limit as u32));
            }
        }
    }

    /// The poll's read of the own game's object pool, every
    /// [`POOL_EVERY`] while it runs in Forge; the pool is forgotten when it
    /// stops.
    pub(super) fn forge_pool_tick(&mut self, app: &mut App, now: Instant) {
        let running = app.forge_game();
        if !running {
            app.forge_variants.live.pool = None;
            app.forge_variants.live.tool = None;
            app.forge_variants.live.refused = None;
        }
        if let Some(next) = pool_due(running, now, self.next_forge_pool) {
            self.next_forge_pool = next;
            self.call(method::CAPACITY, Value::Null, Purpose::ForgeCapacity);
            if self.has_method(method::TOOL) {
                self.call(method::STATUS, Value::Null, Purpose::ForgeTool);
            }
        }
    }

    /// A proposal's answer. Accepted or refused, the list is read again:
    /// a refusal leaves the game's log where it was, and the list says so.
    pub(super) fn forge_propose_answer(
        &mut self,
        app: &mut App,
        result: Result<Value, agent_proto::RpcError>,
    ) {
        if let Err(e) = result {
            app.forge_variants.live.error = Some(e.message.clone());
            app.error(format!("Forge: the game refused the edit: {}", e.message));
        }
        self.forge_things(app);
    }

    pub(super) fn forge_things_answer(
        &mut self,
        app: &mut App,
        result: Result<Value, agent_proto::RpcError>,
    ) {
        let live = &mut app.forge_variants.live;
        match result {
            Ok(reply) => {
                live.things = Some(reply["things"].as_array().cloned().unwrap_or_default());
            }
            Err(e) => live.error = Some(e.message),
        }
    }
}

/// How often the poll reads the paired game's object pool.
pub(super) const POOL_EVERY: Duration = Duration::from_secs(2);

/// When the pool is read next, if it is read at `now`: with the game
/// running in Forge and the last read's time past; `None` otherwise.
pub(super) fn pool_due(running: bool, now: Instant, next: Instant) -> Option<Instant> {
    (running && now >= next).then(|| now + POOL_EVERY)
}

/// The open Forge document, written as the `--map-variant` file, when it
/// is a variant of `level`. Another map's is left out, and the log says so.
fn map_variant_file(app: &mut App, level: &str) -> Result<Option<std::path::PathBuf>, String> {
    let Some(open) = &app.forge_variants.open else {
        return Ok(None);
    };
    if !open.map.eq_ignore_ascii_case(level) {
        let line = format!(
            "Game: {} is a map variant of {}, not of {level}: Forge opens with none",
            open.doc.title, open.map
        );
        app.info(line);
        return Ok(None);
    }
    let bytes = forge_doc::play_form(&open.doc)
        .canonical_json()
        .map_err(|e| e.to_string())?;
    let path = launch::scratch().join(format!("forge.{}", forge::files::variants::VARIANT_EXT));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Some(path))
}

#[cfg(test)]
mod pool_tests {
    use super::*;

    #[test]
    fn the_pool_is_read_every_two_seconds_while_the_game_runs_and_not_after() {
        let t0 = Instant::now();
        let next = pool_due(true, t0, t0).expect("due at once");
        assert_eq!(next, t0 + Duration::from_secs(2));
        assert_eq!(pool_due(true, t0 + Duration::from_secs(1), next), None, "not before 2 s");
        assert_eq!(pool_due(true, t0 + Duration::from_secs(2), next), Some(t0 + Duration::from_secs(4)));
        assert_eq!(pool_due(false, t0 + Duration::from_secs(9), next), None, "a stopped game is not asked");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::sync::{Arc, Mutex};

    use agent::Access;
    use agent_proto::sim::SessionKind;
    use forge_doc::{BlockKind, Edit, Endpoint, EntryOp, OpId, Placement, Print, TagKey};
    use serde_json::{Value, json};

    use super::super::testing::fake::{Game, until};
    use super::super::tests::paired;
    use super::super::Play;
    use super::method;
    use crate::app::forge_variants::{ForgeAction, Open, Origin, tests::doc};
    use crate::app::{Action, App};

    type Calls = Arc<Mutex<Vec<(String, Value)>>>;

    /// The base map's weapon 0, as the invented game names it.
    fn base_weapon() -> Endpoint {
        Endpoint::Base { block: BlockKind::Weapons, index: 0, print: Some(Print([7; 8])) }
    }

    /// `forge.propose` and `forge.things` on the invented game: a proposal
    /// is taken at once, and the things are the base weapon and every
    /// proposal so far.
    fn forge_methods(game: &Game) -> Calls {
        let calls: Calls = Calls::default();
        let log = Arc::clone(&calls);
        game.agent.add_game_method(method::PROPOSE, Access::Act, move |params, _| {
            let mut log = log.lock().unwrap();
            log.push((method::PROPOSE.to_owned(), params));
            let seq = log.iter().filter(|(m, _)| m == method::PROPOSE).count();
            Ok(json!({"entry": {"seq": seq}}))
        });
        let log = Arc::clone(&calls);
        game.agent.add_game_method(method::THINGS, Access::Read, move |params, _| {
            let mut log = log.lock().unwrap();
            log.push((method::THINGS.to_owned(), params));
            let proposed = log.iter().filter(|(m, _)| m == method::PROPOSE).count();
            let mut things = vec![json!({"id": base_weapon(), "kind": "object", "block": "weapons", "own": true, "changed": false})];
            things.extend((0..proposed).map(|n| json!({"id": format!("proposed-{n}"), "changed": true})));
            Ok(json!({"things": things, "left_out": []}))
        });
        calls
    }

    fn of(calls: &Calls, name: &str) -> Vec<Value> {
        calls.lock().unwrap().iter().filter(|(m, _)| m == name).map(|(_, v)| v.clone()).collect()
    }

    /// The editor paired with the invented game, taken as its own game in
    /// Forge (a stand-in child process holds the own game's place), and
    /// the invented variant `Castle` open.
    fn own_forge(tag: &str) -> (crate::play::testing::Temp, Game, App, Play, Calls) {
        let (t, game, mut app, mut play) = paired(tag, "example", SessionKind::Local);
        let calls = forge_methods(&game);
        play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
        play.child_endpoint = play.endpoint().cloned();
        play.own_game = Some(("example".into(), true));
        play.own_forge = true;
        play.update(&mut app);
        assert!(app.forge_game(), "the own game in Forge is up");
        app.forge_variants.open = Some(Open::new("castle", Origin::Store, doc("Castle")));
        (t, game, app, play, calls)
    }

    fn rifle() -> TagKey {
        TagKey { group: "weap".into(), path: "objects\\invented\\rifle".into() }
    }

    #[test]
    fn forge_document_edits_are_proposed_to_the_own_game_and_the_list_follows() {
        let (_t, _game, mut app, mut play, calls) = own_forge("forge-propose");

        // Place: the document's next op, an add with the palette index
        // and the position, is the op the game is sent.
        app.dispatch(Action::Forge(ForgeAction::Place {
            block: BlockKind::Weapons,
            item: rifle(),
            at: [1.0, 2.0, 3.0],
        }));
        until(&mut play, &mut app, "the place's proposal and the list", |_, a| {
            a.forge_variants.live.things.as_ref().is_some_and(|t| t.len() == 2)
        });
        let sent = of(&calls, method::PROPOSE);
        assert_eq!(sent.len(), 1);
        let placed: forge_doc::Op = serde_json::from_value(sent[0]["op"].clone()).unwrap();
        assert_eq!(placed.id, OpId(4));
        assert!(matches!(
            &placed.edit,
            Edit::Placement(Placement::Add { block: BlockKind::Weapons, fields, .. })
                if fields.iter().any(|w| w.field == "position") && fields.iter().any(|w| w.field == "palette index")
        ));
        let open = app.forge_variants.open.as_ref().unwrap();
        assert_eq!(open.doc.ops.last(), Some(&placed), "the document holds the op it sent");
        assert_eq!(app.forge_variants.live.changed(), 1);

        // Move a base entry: the print comes from the game's list.
        app.dispatch(Action::Forge(ForgeAction::Move {
            target: "base:weapons:0".into(),
            at: [4.0, 5.0, 6.0],
        }));
        // Delete an added one.
        app.dispatch(Action::Forge(ForgeAction::Delete { target: "added:2".into() }));
        until(&mut play, &mut app, "the move and the delete", |_, a| {
            a.forge_variants.live.things.as_ref().is_some_and(|t| t.len() == 4)
        });
        let sent: Vec<forge_doc::Op> = of(&calls, method::PROPOSE)
            .into_iter()
            .map(|p| serde_json::from_value(p["op"].clone()).unwrap())
            .collect();
        assert_eq!(sent.len(), 3);
        assert!(matches!(
            &sent[1].edit,
            Edit::Entry(EntryOp::Set { target, write }) if *target == base_weapon() && write.field == "position"
        ), "{:?}", sent[1]);
        assert_eq!(sent[2].edit, Edit::Entry(EntryOp::Remove { target: Endpoint::Added(OpId(2)) }));
        assert_eq!((sent[1].id, sent[2].id), (OpId(5), OpId(6)));
        // Each answer read the list again.
        assert!(of(&calls, method::THINGS).len() >= 2, "the list was read again after the proposals");
        play.stop_game(&mut app);
    }

    #[test]
    fn saved_selection_round_trips_and_places_in_one_undo_step_and_one_proposal() {
        let (_t, _game, mut app, mut play, calls) = own_forge("palette-prefab");
        app.dispatch(Action::Forge(ForgeAction::Select(Some("added:1".into()))));
        app.dispatch(Action::Forge(ForgeAction::ToggleSelection("added:2".into())));
        assert_eq!(app.forge_prefab_save("wall").unwrap()["parts"], 2);
        let (saved, skipped) = forge::files::load_prefabs(&app.data_root()).unwrap();
        assert!(skipped.is_empty());
        assert_eq!(saved[0].pieces.len(), 2);
        assert!(saved[0].grouped);
        let before = app.forge_variants.open.as_ref().unwrap().doc.clone();
        app.forge_prefab_place("wall", [10., 20., 30.]).unwrap();
        let after = &app.forge_variants.open.as_ref().unwrap().doc;
        let batch = after.ops[before.ops.len()..].to_vec();
        assert_eq!(batch.len(), 3, "two objects and their group");
        let placed = crate::app::forge_variants::things(after);
        for (row, at) in placed[2..].iter().zip([[10., 20., 30.], [16., 26., 36.]]) {
            let field = row.fields.iter().find(|(f, _)| f == "position").unwrap();
            assert_eq!(crate::app::forge_variants::value_json(&field.1), json!(at));
        }
        until(&mut play, &mut app, "one batch proposal followed by the list", |_, a| {
            a.forge_variants.live.things.is_some()
        });
        assert_eq!(of(&calls, method::PROPOSE), vec![json!({"ops": batch})]);
        app.dispatch(Action::UndoDoc(crate::app::Doc::Forge));
        let open = app.forge_variants.open.as_ref().unwrap();
        assert_eq!(open.doc, before);
        assert_eq!(open.can(), (false, true));
        play.stop_game(&mut app);
    }

    #[test]
    fn forge_edits_without_an_own_game_stay_in_the_document_and_a_proposal_is_refused() {
        let (_t, game, mut app, mut play) = paired("forge-no-game", "example", SessionKind::Local);
        let calls = forge_methods(&game);
        app.forge_variants.open = Some(Open::new("castle", Origin::Store, doc("Castle")));
        assert!(!app.forge_game());
        app.dispatch(Action::Forge(ForgeAction::Delete { target: "added:1".into() }));
        assert!(app.pairing.requests.is_empty(), "no game in Forge: nothing is sent");
        let ops = app.forge_variants.open.as_ref().unwrap().doc.ops.len();
        assert_eq!(ops, 4, "the edit is the document's");

        // A base entry with no print anywhere is refused before any call.
        app.dispatch(Action::Forge(ForgeAction::Move { target: "base:weapons:3".into(), at: [0.0; 3] }));
        assert_eq!(app.forge_variants.open.as_ref().unwrap().doc.ops.len(), ops);

        // Asked for anyway, a proposal and a refresh are refused by name.
        let op = app.forge_variants.open.as_ref().unwrap().doc.ops[0].clone();
        app.pairing.requests.push(crate::play::pair::Request::ForgePropose(op));
        app.pairing.requests.push(crate::play::pair::Request::ForgeThings);
        for _ in 0..5 {
            play.update(&mut app);
        }
        assert!(calls.lock().unwrap().is_empty(), "{:?}", calls.lock().unwrap());
        let refused = app
            .log()
            .iter()
            .filter(|l| l.status.text().contains("no own game in Forge"))
            .count();
        // Both are refused with the one reason, which is one log line.
        assert_eq!(refused, 1);
        assert!(app.pairing.requests.is_empty(), "both were taken and refused");
    }
}
