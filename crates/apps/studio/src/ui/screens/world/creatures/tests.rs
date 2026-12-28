//! The Creature tool in the World, over an invented level with one creature.
use scenario_edit::fixture;
use scenario_edit::volumes::Frame;

use super::*;
use crate::app::shell_tests::Temp;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use crate::ui::screens::world::tests::{press_tool, window};

fn level(t: &Temp) -> App {
    let map = t.0.join("arena.map");
    let mut bytes = fixture::fixture_with_spare(*b"crea");
    // The test creature needs a flying body to exercise the Flight tool.
    let physics_flags = fixture::META_FILE + fixture::PAYLOADS[3].0 + 0xd4;
    bytes[physics_flags..physics_flags + 4].copy_from_slice(&0x10u32.to_le_bytes());
    std::fs::write(&map, bytes).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.edits_to_target();
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(map));
    app.dispatch(Action::SetAllowGrowth(true));
    app.sync_tags();
    app
}

fn put(app: &mut App) {
    let area = Frame { origin: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], size: [12.0, 10.0, 4.0] };
    app.creature_apply(CreatureAction::Add { name: Some("herd".into()), area }).unwrap();
}

fn click(h: &mut Headless, app: &mut App, target: &str) {
    h.step(app, &Step::Click(target.into(), Button::Left)).unwrap_or_else(|e| panic!("{target}: {e}"));
    h.step(app, &Step::Wait(3)).unwrap();
}

#[test]
fn a_picked_flock_has_its_rows_and_its_graph() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("creature-hand-pick");
    let mut app = level(&t);
    let mut h = window(&mut app, WorldTool::Creature);
    assert!(app.creatures.on);
    assert!(h.scene.find("win:pane-world-level").is_ok());
    app.creature_apply(CreatureAction::Arm(None)).unwrap();
    h.frames(&mut app, 3).unwrap();
    click(&mut h, &mut app, "pane-world-flock>###flock-first");
    assert_eq!(app.creatures.placing, Some(Put::Flock));
    assert!(app.session.flocks().is_empty());
    assert!(h.scene.find("pane-world-flock>###flock-manner").is_ok(), "what the next one is");
    put(&mut app);
    h.step(&mut app, &Step::Wait(3)).unwrap();
    assert!(h.scene.find("pane-world-flock>###flock-creature").is_ok());
    assert!(h.scene.find("pane-world-behaviour>###creature-node-2").is_ok(), "Turn is in the graph");
    assert!(h.scene.find("tools-world>##creature-flight").is_err());
    assert!(h.scene.find("tools-world>##world-snap").is_err());
    assert!(h.scene.find("pane-world-flock>###flock-graph").is_ok());
    let row = |field: &str| h.scene.find(&format!("pane-world-flock>{field}")).unwrap().0;
    assert!(row("##flock-least-press")[1] < row("##flock-most-press")[1]);
    let sizes = [row("##flock-size_low-press"), row("##flock-size_high-press")];
    assert_eq!(sizes[0][1], sizes[1][1]);
    assert!(sizes[0][2] <= sizes[1][0]);
    assert!(app.creatures.life.flies(0), "the fixture has a flying body");
    click(&mut h, &mut app, "pane-world-behaviour>###creature-flight");
    assert!(app.creatures.show_flight);
    assert_eq!(Creatures::default().facts(&app).unwrap().1, "Flight over the last 8 s");
    press_tool(&mut h, &mut app, "###creature-moving");
    assert!(!app.creatures.moving);
    click(&mut h, &mut app, "pane-world-behaviour>##creature-pause");
    assert!(app.creatures.moving);
    click(&mut h, &mut app, "pane-world-behaviour>##creature-restart");
    assert!(app.creatures.show_flight);
    assert_eq!(app.session.flocks().len(), 1);
    assert!(h.scene.find("pane-world-behaviour>###creature-node-2").is_ok());
    // Its area is drawn again from the pane, and a second press puts it back.
    click(&mut h, &mut app, "pane-world-flock>##flock-draw");
    assert_eq!(app.creatures.placing, Some(Put::Area));
    click(&mut h, &mut app, "pane-world-flock>##flock-draw");
    assert_eq!(app.creatures.placing, None);
    // Escape: what is picked, then the tool.
    app.dispatch(Action::StepOut);
    assert_eq!((app.creatures.selected, app.world_tool()), (None, WorldTool::Creature));
    app.dispatch(Action::StepOut);
    assert_eq!((app.world_tool(), app.creatures.on), (WorldTool::Select, false));
}

#[test]
fn the_level_tree_takes_the_creature_tool_and_opens_its_graph() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("creature-level-link");
    let mut app = level(&t);
    put(&mut app);
    app.creature_apply(CreatureAction::Select(None)).unwrap();
    app.filter = "herd".to_owned();
    let mut h = window(&mut app, WorldTool::Select);
    click(&mut h, &mut app, "pane-world-level>###level-flock-0");
    assert_eq!(app.world_tool(), WorldTool::Creature);
    assert_eq!(app.desk().creature_selected(), Some(Pick::Flock(0)));
    assert!(h.scene.find("pane-world-flocks>###flocks-0").is_ok());
    assert!(h.scene.find("pane-world-behaviour>###creature-node-2").is_ok());
}

#[test]
fn the_status_says_what_a_press_does_and_the_facts_what_is_picked() {
    let t = Temp::new("creature-hand-status");
    let mut app = level(&t);
    app.take_world_tool(WorldTool::Creature).unwrap();
    let hand = Creatures::default();
    assert!(hand.status(&app).hint.contains("a new flock of kit"), "{}", hand.status(&app).hint);
    assert_eq!(put_off(&app, Put::Source), Some("Pick a flock first"));
    put(&mut app);
    assert_eq!(put_off(&app, Put::Source), None);
    app.creature_apply(CreatureAction::Arm(Some(Put::Sink))).unwrap();
    assert!(hand.status(&app).hint.contains("a place herd goes to"));
    assert_eq!(hand.facts(&app).map(|f| f.0), Some("herd".into()));
    assert!(hand.status(&app).cells.iter().any(|c| c.words == "1 flock"));
    // One with nowhere to come from is counted, and the pane says it.
    app.creature_apply(CreatureAction::Remove(Pick::Source(0, 0))).unwrap();
    assert!(hand.status(&app).cells.iter().any(|c| c.words == "1 problem"));
}

#[test]
fn the_flock_count_and_list_use_the_chosen_bsp() {
    let t = Temp::new("creature-bsp-count");
    let mut app = level(&t);
    put(&mut app);
    for (name, bsp) in [("lake", 0), ("reeds", 1), ("cave", 1)] {
        let area = Frame { origin: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], size: [12.0, 10.0, 4.0] };
        let index = app.session.flocks().len();
        app.creature_apply(CreatureAction::Add { name: Some(name.into()), area }).unwrap();
        app.creature_apply(CreatureAction::Change { flock: index, change: crate::app::creatures::Change::Structure(bsp), drag: false }).unwrap();
    }
    let count = |app: &App| {
        Creatures::default().status(app).cells.into_iter().find(|c| c.id == "creature-count").unwrap().words
    };
    app.areas.rendered.current = Some(1);
    assert_eq!(count(&app), "2 flocks");
    assert!(app.session.flocks().iter().all(|flock| visible(&app, flock)));
    app.areas.rendered.only = true;
    assert_eq!(app.session.flocks().iter().filter(|flock| visible(&app, flock)).count(), 2);
    app.areas.rendered.current = Some(0);
    assert_eq!(count(&app), "2 flocks");
    app.areas.rendered.current = None;
    assert_eq!(count(&app), "4 flocks");
}
