//! Block-out into the running game (docs/apps/studio/blockout.md, slice 4):
//! the calls each kind of edit makes, in order, against an invented game;
//! a bake clearing the instances; the fallback named in Problems; the bench's
//! line; Play here off with no game. No game, no disc.

use blockout_build::{Brush, Document, Form, Starter, build};
use serde_json::{Value, json};

use super::*;
use crate::app::App;
use crate::app::blockout_bench::play_here_off;

struct Bytes;

impl Encoder for Bytes {
    fn nothing(&self) -> Result<Blocks, String> {
        Ok(Blocks { bsp: (0..8).map(|_| (1, vec![0])).collect(), leaves: (1, vec![0; 8]), mopp: vec![7; 4] })
    }

    fn collision(&self, doc: &Document, _: &Built) -> Result<Blocks, String> {
        let n = doc.brushes.len() as u32;
        Ok(Blocks {
            bsp: (0..8).map(|i| (n, vec![i as u8; n as usize])).collect(),
            leaves: (n, vec![0; 8 * n as usize]),
            mopp: vec![7; 4],
        })
    }
}

/// The invented game: answers what the calls need and records every call.
/// `renders`, `collides` and `bodies` are what its instance consumers say.
struct Game {
    log: Vec<(String, Value)>,
    renders: bool,
    collides: bool,
    bodies: bool,
}

impl Default for Game {
    fn default() -> Self {
        Game { log: Vec::new(), renders: true, collides: true, bodies: true }
    }
}

impl Game {
    fn names(&self) -> Vec<&str> {
        self.log.iter().map(|(n, _)| n.as_str()).collect()
    }

    fn params(&self, name: &str) -> Value {
        self.log.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone()).unwrap_or(Value::Null)
    }
}

impl GameLink for Game {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, GameError> {
        self.log.push((method.to_owned(), params));
        Ok(match method {
            "world.instance.set" => json!({"set": 1, "live": 1, "drawn": self.renders, "collides": self.collides, "bodies": self.bodies}),
            "edit.map" => json!({"epoch": 3}),
            "edit.tags" => json!({"tags": [{"tag": "0xe1000001", "group": "sbsp", "name": "levels\\yard\\yard"}]}),
            "edit.collision.pairs" => json!({"pairs": {"nodes": {"count": 4, "address": 4096}}}),
            "edit.collision.stage" => json!({"stage": 9, "activation": true}),
            _ => json!({}),
        })
    }
}

fn courtyard() -> Document {
    starter_map::Template::named("courtyard")
        .expect("the courtyard template")
        .structure
        .expect("the courtyard has a structure")
}

fn built(doc: &Document) -> Option<Built> {
    build(doc, &Starter::builtin().unwrap()).ok()
}

/// A live path whose structure was built from `before` and whose document is now `after`.
fn live_of(before: &Document, after: &Document) -> Live {
    let mut live = Live::default();
    live.push(before.clone(), after.clone(), built(after));
    live
}

fn first_structure(doc: &Document) -> usize {
    doc.brushes.iter().position(|b| b.form == Form::Structure).expect("a structure brush")
}

/// The courtyard with one more structure brush.
fn with_extra(doc: &Document) -> Document {
    let mut out = doc.clone();
    let mut extra: Brush = doc.brushes[first_structure(doc)].clone();
    extra.id = "extra".to_owned();
    extra.at[0] += 40.0;
    out.brushes.push(extra);
    out
}

const COLLISION: [&str; 5] = ["edit.map", "edit.tags", "edit.collision.pairs", "edit.collision.stage", "edit.collision.commit"];

fn names(calls: &[&str]) -> Done {
    Done::Live { calls: calls.iter().map(|c| (*c).to_owned()).collect() }
}

/// No call asks the game to load a map.
fn no_reload(game: &Game) {
    assert!(game.names().iter().all(|n| !n.starts_with("map") && !n.contains("reload")), "{:?}", game.names());
}

#[test]
fn an_added_brush_is_one_instance_call_and_no_reload() {
    let before = courtyard();
    let after = with_extra(&before);
    let (mut live, mut game) = (live_of(&before, &after), Game::default());
    assert_eq!(run(&mut game, &Bytes, &mut live), names(&["world.instance.set"]));
    no_reload(&game);
    let set = game.params("world.instance.set");
    let i = &set["instances"][0];
    assert_eq!((i["id"].as_str(), i["light"].as_str()), (Some("extra"), Some("quick")));
    assert!(!i["hulls"].as_array().unwrap().is_empty());
    let face = &i["hulls"][0]["faces"][0];
    assert!(face["ring"].as_array().is_some_and(|r| r.len() >= 3) && face["material"].is_string(), "{face}");
    assert!(i["hulls"][0]["planes"][0].as_array().is_some_and(|p| p.len() == 4));
    assert_eq!(live.line().as_deref(), Some("1 brush live as instances; reload to bake"));
    assert!(live.stale.is_empty(), "a new brush replaces nothing built");
}

#[test]
fn moving_or_resizing_a_built_brush_is_an_instance_and_its_old_collision_going() {
    let before = courtyard();
    for resize in [false, true] {
        let mut after = before.clone();
        let i = first_structure(&after);
        if resize {
            after.brushes[i].size[0] -= 16;
        } else {
            after.brushes[i].at[0] += 1.0;
        }
        let (mut live, mut game) = (live_of(&before, &after), Game::default());
        let mut want = vec!["world.instance.set"];
        want.extend(COLLISION);
        assert_eq!(run(&mut game, &Bytes, &mut live), names(&want), "resize: {resize}");
        no_reload(&game);
        let id = after.brushes[i].id.clone();
        assert!(live.held.contains_key(&id) && live.stale.contains(&id));
        let commit = game.params("edit.collision.commit");
        assert_eq!((commit["mode"].clone(), commit["stage"].clone()), (json!("rebuild"), json!(9)));
        assert_eq!(commit["was"], json!({"nodes": {"count": 4, "address": 4096}}));
        assert_eq!(game.params("edit.collision.stage")["target"], json!({"structure": "0xe1000001"}));
        let line = live.line().unwrap();
        assert!(line.starts_with("1 brush live as instances; reload to bake") && line.contains("still drawn"), "{line}");
    }
}

#[test]
fn removing_a_built_brush_commits_the_collision_without_it() {
    let before = courtyard();
    let mut after = before.clone();
    let i = first_structure(&after);
    let gone = after.brushes.remove(i).id;
    let (mut live, mut game) = (live_of(&before, &after), Game::default());
    assert_eq!(run(&mut game, &Bytes, &mut live), names(&COLLISION));
    assert!(live.stale.contains(&gone) && live.held.is_empty());
}

#[test]
fn the_last_brush_goes_and_nothing_is_solid() {
    let mut before = courtyard();
    before.brushes.truncate(first_structure(&before) + 1);
    let mut after = before.clone();
    after.brushes.clear();
    let mut live = Live::default();
    live.push(before, after, None);
    let mut game = Game::default();
    assert_eq!(run(&mut game, &Bytes, &mut live), names(&COLLISION));
    let blocks = StructureEncoder.nothing().expect("a collision the game takes");
    assert!(blocks.bsp.iter().any(|(n, _)| *n > 0) && !blocks.mopp.is_empty());
}

#[test]
fn the_ground_of_the_built_map_is_taken_out_of_the_game_solid_and_drawn() {
    let mut game = Game::default();
    let solid = Bytes.nothing().unwrap();
    take_ground_out(&mut game, "yard", Some(&solid), &[[0, 2], [0, 3]]).unwrap();
    let mut want = COLLISION.to_vec();
    want.extend(["render.toggle", "render.toggle"]);
    assert_eq!(game.names(), want);
    assert_eq!(game.params("render.toggle"), json!({"name": "structure.cluster0.part2", "on": false}));
    // The collision went already, with a brush that did.
    let mut game = Game::default();
    take_ground_out(&mut game, "yard", None, &[[1, 0]]).unwrap();
    assert_eq!(game.names(), ["render.toggle"]);
}

#[test]
fn a_starter_material_is_an_instance_and_no_collision() {
    let before = courtyard();
    let starter = Starter::builtin().unwrap();
    let slot = starter.sets.values().next().and_then(|m| m.first()).expect("a starter material");
    let mut after = before.clone();
    let i = first_structure(&after);
    after.brushes[i].faces.insert("wall".to_owned(), format!("starter/{slot}"));
    let (mut live, mut game) = (live_of(&before, &after), Game::default());
    assert_eq!(run(&mut game, &Bytes, &mut live), names(&["world.instance.set"]));
    let set = game.params("world.instance.set");
    let materials: Vec<&str> = set["instances"][0]["hulls"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|h| h["faces"].as_array().unwrap())
        .filter_map(|f| f["material"].as_str())
        .collect();
    assert!(materials.contains(&format!("starter/{slot}").as_str()), "{materials:?}");
    assert!(live.stale.is_empty());
}

#[test]
fn a_brush_back_as_it_was_built_loses_its_instance() {
    let before = courtyard();
    let after = with_extra(&before);
    let (mut live, mut game) = (live_of(&before, &after), Game::default());
    run(&mut game, &Bytes, &mut live);
    // The brush is removed again: the instance goes, and nothing built changed.
    live.push(after.clone(), before.clone(), built(&before));
    let mut game = Game::default();
    assert_eq!(run(&mut game, &Bytes, &mut live), names(&["world.instance.remove"]));
    assert_eq!(game.params("world.instance.remove"), json!({"ids": ["extra"]}));
    assert!(live.held.is_empty() && live.line().is_none());
}

#[test]
fn a_group_or_a_kind_tells_the_game_nothing() {
    let before = courtyard();
    let mut after = before.clone();
    let i = first_structure(&after);
    after.brushes[i].group = Some("bay".to_owned());
    after.brushes[i].kind = Some("cover".to_owned());
    let (mut live, mut game) = (live_of(&before, &after), Game::default());
    assert_eq!(run(&mut game, &Bytes, &mut live), Done::Nothing);
    assert!(game.log.is_empty());
}

#[test]
fn a_bake_clears_the_instances_and_measures_later_edits_against_the_new_structure() {
    let before = courtyard();
    let after = with_extra(&before);
    let (mut live, mut game) = (live_of(&before, &after), Game::default());
    run(&mut game, &Bytes, &mut live);
    assert_eq!(live.held.len(), 1);

    // The map was built again from the document and loaded: the instances are gone.
    live.bake(after.clone());
    assert!(live.held.is_empty() && live.stale.is_empty() && live.line().is_none());
    assert!(live.bake_pending);
    let mut game = Game::default();
    assert_eq!(run_bake(&mut game, &mut live), names(&["world.instance.clear"]));
    assert!(!live.bake_pending);

    // `extra` is built now: moving it is an instance and a collision, like any built brush.
    let mut moved = after.clone();
    moved.brushes.last_mut().unwrap().at[1] += 1.0;
    live.push(after.clone(), moved.clone(), built(&moved));
    let mut want = vec!["world.instance.set"];
    want.extend(COLLISION);
    assert_eq!(run(&mut Game::default(), &Bytes, &mut live), names(&want));
    assert!(live.stale.contains("extra"));
}

#[test]
fn what_the_live_path_does_not_cover_falls_back_and_says_why() {
    let before = courtyard();
    let i = first_structure(&before);
    let mut cut = with_extra(&before);
    cut.brushes.last_mut().unwrap().form = Form::Cut;
    cut.brushes.last_mut().unwrap().id = "hole".to_owned();
    let mut piece = before.clone();
    let mut crate_: Brush = before.brushes[i].clone();
    crate_.id = "crate".to_owned();
    crate_.form = Form::Piece;
    piece.brushes.push(crate_);
    let mut base = before.clone();
    base.base = "elsewhere".to_owned();

    for (name, after, word) in [("cut", cut, "cut"), ("piece", piece, "piece"), ("base", base, "base")] {
        let (mut live, mut game) = (live_of(&before, &after), Game::default());
        let Done::Reload(why) = run(&mut game, &Bytes, &mut live) else { panic!("{name}") };
        assert!(why.contains(word), "{name}: {why}");
        assert!(game.log.is_empty(), "{name}: nothing is sent: {:?}", game.names());
        assert!(live.held.is_empty());
    }
}

#[test]
fn a_game_that_does_not_draw_instances_falls_back_named() {
    let before = courtyard();
    let after = with_extra(&before);
    for (renders, collides, bodies) in [
        (false, true, true),
        (true, false, true),
        (true, true, false),
        (false, false, false),
    ] {
        let (mut live, mut game) = (live_of(&before, &after), Game { renders, collides, bodies, ..Game::default() });
        let Done::Reload(why) = run(&mut game, &Bytes, &mut live) else { panic!("{renders} {collides} {bodies}") };
        assert!(why.contains("does not draw, collide with or give bodies"), "{why}");
        assert_eq!(game.names(), ["world.instance.set"], "nothing else is sent to such a game");
        assert!(live.held.is_empty(), "the edit is not held as shown");
    }
}

#[test]
fn a_game_with_no_bodies_gets_the_fallback_row_and_one_with_all_three_does_not() {
    let before = courtyard();
    let after = with_extra(&before);
    let t = std::env::temp_dir().join(format!("h2-blockout-live-bodies-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    std::fs::create_dir_all(&t).unwrap();
    let mut app = App::new();
    app.set_data_root(t.join("data"));
    app.blockout.open_in_memory("yard", before.clone(), None);

    let mut live = live_of(&before, &after);
    let mut game = Game { bodies: false, ..Game::default() };
    let done = run(&mut game, &Bytes, &mut live);
    assert!(matches!(done, Done::Reload(_)), "bodies false falls back");
    app.blockout.live.finish(done);
    app.refresh_problems(Some("build"));
    assert_eq!(app.problems.rows.iter().filter(|p| p.code == CODE).count(), 1, "{:?}", app.problems.rows);

    let mut live = live_of(&before, &after);
    let done = run(&mut Game::default(), &Bytes, &mut live);
    assert!(matches!(done, Done::Live { .. }), "drawn, collides and bodies go live");
    app.blockout.live.finish(done);
    app.refresh_problems(Some("build"));
    assert!(app.problems.rows.iter().all(|p| p.code != CODE));
    let _ = std::fs::remove_dir_all(&t);
}

#[test]
fn the_fallback_is_a_row_of_problems_until_an_edit_goes_live() {
    let t = std::env::temp_dir().join(format!("h2-blockout-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    std::fs::create_dir_all(&t).unwrap();
    let mut app = App::new();
    app.set_data_root(t.join("data"));
    app.blockout.open_in_memory("yard", courtyard(), None);

    app.blockout.live.finish(Done::Reload("hole is a cut: it shapes the structure around an edit".to_owned()));
    app.refresh_problems(Some("build"));
    let rows: Vec<_> = app.problems.rows.iter().filter(|p| p.code == CODE).collect();
    assert_eq!(rows.len(), 1, "{:?}", app.problems.rows);
    assert_eq!(rows[0].source, "build");
    assert_eq!(rows[0].target, "yard");
    assert!(rows[0].message.contains("hole is a cut"), "{}", rows[0].message);
    assert!(rows[0].message.contains("map.reload") && rows[0].message.contains("workspace::build"), "{}", rows[0].message);

    app.blockout.live.finish(Done::Live { calls: vec!["world.instance.set".to_owned()] });
    app.refresh_problems(Some("build"));
    assert!(app.problems.rows.iter().all(|p| p.code != CODE));
    let _ = std::fs::remove_dir_all(&t);
}

#[test]
fn edits_before_the_game_is_driven_join_into_one_measured_from_the_first_build() {
    let a = courtyard();
    let mut b = a.clone();
    let i = first_structure(&b);
    b.brushes[i].at[0] += 1.0;
    let mut c = b.clone();
    c.brushes[i].at[0] += 1.0;
    let mut live = Live::default();
    live.push(a.clone(), b.clone(), None);
    live.push(b, c.clone(), None);
    assert_eq!(live.baked.as_ref(), Some(&a));
    assert_eq!(live.pending.map(|p| p.after), Some(c));
}

#[test]
fn an_edit_in_the_mode_is_noted_for_the_game() {
    let t = std::env::temp_dir().join(format!("h2-blockout-live-note-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    std::fs::create_dir_all(&t).unwrap();
    let mut app = App::new();
    app.set_data_root(t.join("data"));
    let doc = courtyard();
    app.blockout.open_in_memory("yard", doc.clone(), None);
    assert!(app.blockout.live.pending.is_none());
    let mut moved = doc.clone();
    let i = first_structure(&moved);
    moved.brushes[i].at[0] += 1.0;
    app.blockout.commit(&app.tool_store(), moved.clone(), "move".to_owned()).expect("committed");
    let p = app.blockout.live.pending.as_ref().expect("the edit is noted");
    assert_eq!(p.after, moved);
    assert!(p.new.is_some());
    assert_eq!(app.blockout.live.baked.as_ref(), Some(&doc));
    // A reload that binds bakes the document as it is.
    app.blockout.baked();
    assert_eq!(app.blockout.live.baked.as_ref(), Some(&moved));
    assert!(app.blockout.live.bake_pending);
    let _ = std::fs::remove_dir_all(&t);
}

#[test]
fn play_here_is_off_with_no_game_and_asks_for_the_move_with_one() {
    let mut app = App::new();
    let why = play_here_off(&app).expect("no game is paired");
    assert!(why.contains("No game is paired"), "{why}");
    assert_eq!(app.blockout_play_here(), Err(why.to_owned()));
    assert!(app.pairing.requests.is_empty(), "nothing is asked of a game that is not there");

    app.pairing.published = Some(json!({"state": "connected"}));
    assert_eq!(play_here_off(&app), None);
    assert_eq!(app.blockout_play_here(), Ok(()));
    assert_eq!(app.pairing.requests.as_slice(), [crate::play::pair::Request::PlayHere]);
    assert!(app.preview.focus_game);
}
