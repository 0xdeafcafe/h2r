//! The World as a person works it: what a press of each part does, and
//! what is shown in each state.

use dear_imgui_rs::Key;
use scenario_edit::BlockKind;
use scenario_edit::layers::LayerId;

use super::*;
use crate::app::environment::SkyPick;
use crate::app::game_setup::MapMode;
use crate::app::level_fog::Whose;
use crate::app::sky_list::SkyTab;
use crate::app::world_tool;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};
use crate::ui::content_rows;

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap();
    frames(h, app, 3);
}

/// Press a World tool directly or from the bar's overflow.
pub(super) fn press_tool(h: &mut Headless, app: &mut App, id: &str) {
    let toolbar = format!("tools-world>{id}");
    if h.scene.find(&toolbar).is_ok() {
        press(h, app, &toolbar);
    } else {
        press(h, app, "tools-world>##world-more");
        let overflow = format!("##Popup>{id}");
        press(h, app, &overflow);
        if h.scene.find(&overflow).is_ok() {
            h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
        }
    }
}

/// `app`'s window with `tool` in hand, for the tools' own tests. Hold
/// `ONE_CONTEXT`.
pub(super) fn window(app: &mut App, tool: WorldTool) -> Headless {
    let mut h = Headless::new([1600.0, 1000.0], 1.0).unwrap();
    frames(&mut h, app, 2);
    app.take_world_tool(tool).unwrap();
    frames(&mut h, app, 4);
    h
}

/// `test` in a window with the invented level open.
fn world(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    world_of([1440.0, 900.0], name, test);
}

fn world_of(size: [f32; 2], name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new(size, 1.0).unwrap();
    let dir = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    app.dispatch(Action::OpenSource(dir.map("example")));
    app.dispatch(Action::Select(None));
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

#[test]
fn the_game_pane_lasts_one_round_and_changes_eyes_without_changing_the_tool() {
    use crate::play::{camera::Mode, warm::PlayState};
    world("world-round-drawer", |h, app| {
        let tool = app.world_tool();
        let player = "tools-world>###world-play-player";
        assert!(h.scene.find(player).is_err());
        app.pairing.play_state = PlayState::Playing;
        frames(h, app, 5);
        assert!(h.scene.find("tools-world>###world-play-input").is_ok());
        assert!(h.scene.find("tools-world>##world-snap").is_err());
        press(h, app, "tools-world>Spartan###world-play-player");
        assert_eq!(app.pairing.view.mode(), Mode::Player);
        press(h, app, "tools-world>Free cam###world-play-editor");
        assert_eq!(app.pairing.view.mode(), Mode::Editor);
        assert_eq!(app.world_tool(), tool);
        app.pairing.play_state = PlayState::Warm;
        frames(h, app, 4);
        assert!(h.scene.find(player).is_err());
        assert!(h.scene.find("tools-world>###world-play-input").is_err());
        assert!(h.scene.find("tools-world>##world-snap").is_ok());
    });
}

#[test]
fn a_level_opens_with_its_tools_its_options_and_its_panes() {
    world("world-parts", |h, _app| {
        for part in [
            "win:screen-world",
            "strip-world>##select",
            "strip-world>##place",
            "strip-world>##light",
            "tools-world>##world-snap",
            "tools-world>##world-drop",
            "tools-world>##world-box",
            "tools-world>##world-duplicate",
            "tools-world>##world-mirror",
            "pane-world-level>##level-show",
            "pane-world-level>##level-add",
            "tools-world>###world-view",
            "tools-world>###world-lighting",
            "pane-world-level>##find-in-level",
            "pane-world-level>###scenery",
            "win:pane-world-properties",
            "pane-world-properties>##properties-copy",
            "pane-world-properties>##placed-search",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        assert!(h.scene.find("tools-world>###world-plays-as").is_err());
        assert!(h.scene.find("win:side-rail").is_err(), "the old rail is gone from the World");
    });
}

#[test]
fn the_level_root_folds_and_a_new_selection_opens_it() {
    world("world-root", |h, app| {
        let root = "pane-world-level>###level-root";
        let scenery = "pane-world-level>###scenery";
        let y = |id| h.scene.find(id).unwrap().0[1];
        assert_eq!(y(root) - y("pane-world-level>##find-in-level"), size::PANE_SEARCH - 4.0 + space::GROUP);
        press(h, app, root);
        assert!(h.scene.find(scenery).is_err());
        app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
        frames(h, app, 3);
        assert!(h.scene.find(scenery).is_ok());
    });
}

#[test]
fn a_tool_pressed_is_in_hand_with_its_handles_and_escape_puts_place_away() {
    world("world-tools", |h, app| {
        press(h, app, "strip-world>##rotate");
        assert_eq!(app.world_tool(), WorldTool::Rotate);
        assert_eq!(h.studio.viewport.op, GizmoOp::Rotate);
        app.world.piece = Some(world_tool::block_piece(BlockKind::Weapons));
        press(h, app, "strip-world>##place");
        assert_eq!(h.studio.viewport.placing, Some((BlockKind::Weapons, None)));
        assert!(h.scene.find("tools-world>##place-drop").is_ok(), "the bar is Place's");
        // Place has the keyboard in the search for a piece: the first Escape
        // leaves that, and the next, over the picture, is the tool's.
        h.step(app, &Step::Move("win:screen-world".into())).unwrap();
        for _ in 0..2 {
            h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
            frames(h, app, 2);
        }
        assert_eq!(app.world_tool(), WorldTool::Select);
        assert!(!h.studio.viewport.tool_armed());
        assert_eq!(h.studio.viewport.op, GizmoOp::Translate);
    });
}

#[test]
fn what_a_menu_arms_takes_its_tool_and_keeps_what_it_armed() {
    world("world-adopts", |h, app| {
        h.studio.viewport.arm_place(BlockKind::Scenery, Some(0));
        frames(h, app, 2);
        assert_eq!(app.world_tool(), WorldTool::Place);
        assert_eq!(h.studio.viewport.placing, Some((BlockKind::Scenery, Some(0))), "a copy of that one");
        h.studio.viewport.arm_volume();
        frames(h, app, 2);
        assert_eq!(app.world_tool(), WorldTool::Volume);
        assert!(h.studio.viewport.drawing_volume);
        app.take_world_tool(WorldTool::Move).unwrap();
        frames(h, app, 2);
        assert!(!h.studio.viewport.tool_armed(), "put away, it is not armed");
        h.studio.viewport.op = GizmoOp::Scale;
        frames(h, app, 2);
        assert_eq!(app.world_tool(), WorldTool::Scale);
    });
}

#[test]
fn a_tool_brings_its_pane_and_the_old_tools_bring_theirs() {
    world("world-panes", |h, app| {
        press(h, app, "strip-world>##sky");
        assert!(h.scene.find("win:pane-world-sky").is_ok());
        assert_eq!(app.level_tab(), Some(LevelTab::Environment));
        press(h, app, "strip-world>##move");
        assert!(h.scene.find("win:pane-world-properties").is_ok());
        assert_eq!(app.level_tab(), Some(LevelTab::Outliner));
        press(h, app, "strip-world>##place");
        assert!(h.scene.find("pane-world-library>##library-pieces-find").is_ok(), "Place brings the pieces");
        assert!(!app.world.pieces_asked, "once");
        press(h, app, "strip-world>##move");
        app.choose_level_tab(LevelTab::Lighting);
        frames(h, app, 3);
        assert_eq!(app.world_tool(), WorldTool::Light);
        app.choose_level_tab(LevelTab::Playtest);
        frames(h, app, 3);
        assert!(h.scene.find("win:pane-world-playtest").is_ok());
        press(h, app, "pane-world-playtest>##aside-leave");
        assert_eq!(app.level_tab(), Some(LevelTab::Outliner));
        assert!(h.scene.find("win:pane-world-playtest").is_err(), "Done puts the pane away");
    });
}

#[test]
fn a_mode_that_the_level_cannot_take_says_why_and_offers_another() {
    world("world-mode", |h, app| {
        for (mode, pane) in [(MapMode::Firefight, "firefight"), (MapMode::Siege, "siege")] {
            app.choose_level_tab(mode.tab());
            frames(h, app, 3);
            assert!(h.scene.find(&format!("win:pane-world-{pane}")).is_ok(), "{pane}");
            let part = if app.map_mode_blocker().is_some() { format!("{pane}-off") } else { format!("{pane}-save") };
            assert!(h.scene.items.iter().any(|i| i.label.contains(&part)), "{part}");
        }
        assert!(h.scene.find("win:pane-world-firefight").is_err(), "one is in front at a time");
    });
}

#[test]
fn physics_has_a_pane_until_it_is_put_away() {
    world("world-physics", |h, app| {
        press(h, app, "strip-world>##place");
        content_rows::run(app, content_rows::Row::EnginePhysics);
        frames(h, app, 4);
        assert!(h.scene.find("win:pane-world-physics").is_ok());
        assert_eq!(app.world_tool(), WorldTool::Place, "the tool in hand stays");
        assert!(h.scene.find("pane-world-physics>###physics-near").is_err(), "no game runs the level");
        press(h, app, "pane-world-physics>###physics-run");
        press(h, app, "pane-world-physics>###physics-step");
        assert!(app.pairing.requests.is_empty(), "both are off with no game");
        press(h, app, "pane-world-physics>###physics-shapes");
        assert!(h.scene.items.iter().any(|i| i.label.contains("physics-model")), "a model can be picked with no game");
        press(h, app, "pane-world-physics>##aside-leave");
        assert!(!app.physics_lab.open);
        assert!(h.scene.find("win:pane-world-physics").is_err());
    });
}

#[cfg(unix)]
#[test]
fn a_thing_of_the_game_is_followed_and_let_go() {
    use crate::play::testing::fake;
    world_of([1440.0, 1600.0], "world-physics-game", |h, app| {
        let game = fake::Game::start("world-physics", "example", agent_proto::sim::SessionKind::Local);
        game.allow_world_query();
        let play = &mut h.studio.play.play;
        play.pair(app, agent_proto::Endpoint::Unix(game.path.clone()));
        fake::until(play, app, "the level", |p, _| p.map() == Some("example"));
        // The game reads nothing: it has none of the bodies the test has.
        let _still = game.boundary.lock().unwrap();
        content_rows::run(app, content_rows::Row::EnginePhysics);
        frames(h, app, 4);
        assert!(app.physics_lab.live());
        // The rows are as many as the game answers, so its answers would
        // move what is pressed.
        app.physics_lab.hold_still();
        let thing = agent_proto::havok::Body { entity: "000000aa".into(), state: "active".into(), object: Some("crate.1".into()), ..Default::default() };
        app.physics_lab.bodies = vec![thing];
        frames(h, app, 2);
        press(h, app, "pane-world-physics>###physics-body-000000aa");
        assert_eq!(app.physics_lab.subject().and_then(|s| s.object.as_deref()), Some("crate.1"));
        app.physics_lab.record(0, [1.0, 0.0, 0.0]);
        frames(h, app, 2);
        assert!(h.scene.find("pane-world-physics>##physics-speed").is_ok());
        app.physics_lab.pick(0);
        frames(h, app, 2);
        press(h, app, "pane-world-physics>###physics-latest");
        assert!(app.physics_lab.following());
        press(h, app, "pane-world-physics>###physics-stop");
        assert!(app.physics_lab.subject().is_none());
        assert!(h.scene.find("pane-world-physics>##physics-speed").is_err());
    });
}

/// However many things the game has, and whatever it says of itself, every
/// button of the pane is where it was.
#[cfg(unix)]
#[test]
fn what_the_game_answers_moves_no_button_of_physics() {
    use crate::app::physics_lab::Subject;
    use crate::play::testing::fake;
    const PARTS: [&str; 9] = ["run", "step", "around", "latest", "look", "stop", "clear", "events", "shapes"];
    world_of([1440.0, 2200.0], "world-physics-still", |h, app| {
        let game = fake::Game::start("world-physics-still", "example", agent_proto::sim::SessionKind::Local);
        game.allow_world_query();
        let play = &mut h.studio.play.play;
        play.pair(app, agent_proto::Endpoint::Unix(game.path.clone()));
        fake::until(play, app, "the level", |p, _| p.map() == Some("example"));
        // The game reads nothing: it has none of the bodies the test has.
        let _still = game.boundary.lock().unwrap();
        content_rows::run(app, content_rows::Row::EnginePhysics);
        frames(h, app, 4);
        app.physics_lab.select(Some(Subject::object("crate.0")));
        let mut at = Vec::new();
        let mut look = |h: &mut Headless, app: &mut App| {
            frames(h, app, 2);
            at.push(PARTS.map(|part| h.scene.find(&format!("pane-world-physics>###physics-{part}")).unwrap().0));
        };
        // It is followed, and not read yet.
        look(h, app);
        for count in [0, 1, 30] {
            let body = |n| agent_proto::havok::Body { entity: format!("{n:08x}"), state: "active".into(), object: Some(format!("crate.{n}")), ..Default::default() };
            let lab = &mut app.physics_lab;
            lab.bodies = (0..count).map(body).collect();
            lab.record(count as u64, [1.0, 0.0, 0.0]);
            lab.against(count);
            lab.happened(count);
            for note in [None, Some("the game did not answer; asking again".to_owned())] {
                app.physics_lab.note = note;
                app.physics_lab.gone = !app.physics_lab.gone;
                look(h, app);
            }
        }
        assert!(at.iter().all(|a| *a == at[0]), "{at:#?}");
    });
}

#[test]
fn block_out_has_a_pane_while_it_is_on() {
    world("world-blockout", |h, app| {
        let doc = "map: yard\nbase: coagulation\ngrid: 16\nbrushes:\n  - {id: ramp, kind: ramp, shape: ramp, size: [512, 256, 128], at: [0, 0, 0]}\n";
        app.blockout.open_in_memory("yard", blockout_build::Document::parse(doc).unwrap(), None);
        frames(h, app, 4);
        assert!(app.blockout.on);
        press(h, app, "pane-world-blockout>##blockout-cut");
        assert!(app.blockout.new_cut);
        press(h, app, "pane-world-blockout>###blockout-shape");
        press(h, app, "###menu-blockout-shape-2");
        assert_eq!(app.blockout.tool, "wall");
        assert!(h.scene.find("pane-world-blockout>###brush-form").is_err(), "none is picked");
        app.blockout.selected = Some("ramp".into());
        frames(h, app, 4);
        assert!(h.scene.find("pane-world-blockout>###brush-form").is_ok());
        press(h, app, "pane-world-blockout>###blockout-leave");
        assert!(!app.blockout.on);
        assert!(h.scene.find("win:pane-world-blockout").is_err());
    });
}

#[test]
fn escape_leaves_block_out_and_its_tools_are_the_strips() {
    world("world-blockout-out", |h, app| {
        let doc = "map: yard\nbase: coagulation\ngrid: 16\nbrushes:\n  - {id: ramp, kind: ramp, shape: ramp, size: [512, 256, 128], at: [0, 0, 0]}\n";
        app.blockout.open_in_memory("yard", blockout_build::Document::parse(doc).unwrap(), None);
        frames(h, app, 4);
        for part in ["##select", "##move", "##rotate", "##scale"] {
            assert!(h.scene.find(&format!("strip-world>{part}")).is_ok(), "{part}");
        }
        assert!(app.blockout.on);
        h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
        frames(h, app, 3);
        assert!(!app.blockout.on);
        assert!(h.scene.find("win:pane-world-blockout").is_err());
    });
}

#[test]
fn a_row_of_the_level_selects_hides_and_folds() {
    world("world-level", |h, app| {
        let row = "pane-world-level>###place:scenery:0";
        press(h, app, row);
        assert_eq!(app.session.selected(), Some((BlockKind::Scenery, 0)));
        press(h, app, "pane-world-level>##scenery-trail");
        assert!(!app.layers.placement(BlockKind::Scenery));
        press(h, app, "pane-world-level>##scenery-trail");
        assert!(app.layers.placement(BlockKind::Scenery));
        press(h, app, "pane-world-level>###scenery");
        assert!(h.scene.find(row).is_err(), "a press on the group folds it");
        app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
        frames(h, app, 2);
        app.dispatch(Action::Select(Some((BlockKind::Scenery, 0))));
        frames(h, app, 3);
        assert!(h.scene.find(row).is_ok(), "what is selected elsewhere is shown here");
    });
}

#[test]
fn a_search_leaves_what_fits_and_says_when_nothing_does() {
    world("world-search", |h, app| {
        app.filter = "no such thing".into();
        frames(h, app, 2);
        assert!(h.scene.find("pane-world-level>###scenery").is_err());
        press(h, app, "pane-world-level>###level-none");
        assert_eq!(app.filter, "", "Clear empties it");
        assert!(h.scene.find("pane-world-level>###scenery").is_ok());
    });
}

#[test]
fn the_bar_changes_the_snap_the_light_and_what_is_shown() {
    world("world-bar", |h, app| {
        press(h, app, "tools-world>##world-snap");
        let snap = h.studio.viewport.snap;
        assert!(snap.grid && snap.angle);
        press(h, app, "tools-world>###world-grid");
        press(h, app, "###menu-world-grid-3");
        assert_eq!(h.studio.viewport.snap.grid_step, 1.0);
        let lit = app.lighting;
        press(h, app, "tools-world>##world-light");
        assert_ne!(app.lighting, lit);
        press(h, app, "tools-world>###world-show");
        press(h, app, "###menu-show-often-0");
        assert!(app.layers.marked(LayerId::SpawnPoints), "Player starts");
    });
}

#[test]
fn a_tag_and_a_row_of_the_level_can_be_carried_onto_the_picture() {
    let tag = Cargo::Tag { path: "objects\\rock".into(), class: "scen".into() };
    assert!(matches!(load(&tag), Some(Load::Tag(Payload::Tag(asset))) if asset == "tag:scen:objects\\rock"));
    assert!(matches!(load(&Cargo::Thing("place:weapons:2".into())), Some(Load::Copy(BlockKind::Weapons, 2))));
    assert!(matches!(load(&Cargo::Structure("tower".into())), Some(Load::Structure(key)) if key == "tower"));
    assert!(load(&Cargo::Colour(crate::ui::kit::colour::Colour::default())).is_none());
}

#[test]
fn an_empty_tool_can_leave_the_next_action_to_its_pane() {
    let app = App::new();
    assert_eq!(World::default().status(&app).hint, "Open a level to work on it.");
    for hand in hand::all() {
        let hint = hand.status(&app).hint;
        if hint.is_empty() {
            assert!(!hand.panes(&app).is_empty(), "{} needs a pane with a next action", hand.name());
        } else {
            assert!(hint.ends_with('.'), "{}: {hint}", hand.name());
        }
        assert!(!hand.does().is_empty() && !hand.does().ends_with('.'), "{}", hand.name());
    }
}

/// A thing the game says is under the pointer, with no tag behind it that
/// the invented level holds.
fn drawn(kind: &str, more: serde_json::Value) -> agent_proto_render::PickRecord {
    let mut v = serde_json::json!({
        "id": [1, 2], "key": format!("{kind}:1:2"), "kind": kind, "label": kind, "distance": 3.0, "point": [1.0, 2.0, 0.5], "tested": "triangles",
    });
    v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    serde_json::from_value(v).unwrap()
}

#[test]
fn campaign_properties_show_mission_facts_and_leave_camera_marks_to_their_tool() {
    world("world-mission", |h, app| {
        let dir = Temp::new("world-campaign-facts");
        let path = dir.map("mission");
        let mut bytes = std::fs::read(&path).unwrap();
        // The invented cache has player starts. Change only the header's type.
        bytes[0x140..0x144].copy_from_slice(&0u32.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
        app.dispatch(Action::OpenSource(path));
        app.dispatch(Action::Select(None));
        for hidden in [false, true] {
            app.cinematics.hide_points = hidden;
            frames(h, app, 4);
            assert_eq!(app.cinematics.hide_points, hidden);
        }
        let has = |part: &str| h.scene.find(&format!("pane-world-properties>##{part}")).is_ok();
        for part in ["level-mission", "level-difficulty", "level-starts", "level-objectives"] {
            assert!(has(part), "{part}");
        }
        for part in ["level-plays-0", "level-items-of", "level-xbox-of"] {
            assert!(!has(part), "{part}");
        }
    });
}

#[test]
fn properties_is_the_level_until_something_is_picked() {
    world("world-properties-level", |h, app| {
        let has = |h: &Headless, part: &str| h.scene.find(&format!("pane-world-properties>##{part}")).is_ok();
        for part in ["level-name", "level-kind", "level-shown", "level-picture", "level-plays-0", "level-faces", "level-items-of", "level-xbox-of", "level-more", "level-file"] {
            assert!(has(h, part), "{part}");
        }
        assert!(!has(h, "level-mission"));
        let rect = |id: &str| h.scene.find(&format!("pane-world-properties>{id}")).unwrap().0;
        let picture = rect("##level-picture");
        assert!(picture[1] >= rect("###level-shown")[3], "the picture covers Shown to players");
        assert!(picture[3] <= rect("###level-plays")[1], "the next section covers the picture");
        // What nothing changes has no mark beside it.
        for part in ["level-kind", "level-faces", "level-xbox"] {
            assert!(!has(h, &format!("{part}-mark")), "{part}");
        }
        assert!(!has(h, "level-size") && !has(h, "level-scenario"), "what is read of it waits to be asked for");
        press(h, app, "pane-world-properties>###level-more");
        assert!(has(h, "level-size") && has(h, "level-scripts") && !has(h, "level-scripts-mark"));
        press(h, app, "pane-world-properties>###level-more");
        press(h, app, "pane-world-properties>###level-file");
        assert!(has(h, "level-scenario"), "the file opens");
        app.dispatch(Action::Select(Some((BlockKind::Scenery, 0))));
        frames(h, app, 3);
        assert!(!has(h, "level-limits"));
    });
}

/// The name and what players are told are typed in Properties too, and one
/// Undo takes each back.
#[test]
fn a_level_is_named_in_properties() {
    world("world-properties-name", |h, app| {
        let form = app.session.form_defaults();
        app.save_map_package(&form);
        frames(h, app, 3);
        for (part, words) in [("level-name", "Yard"), ("level-says", "A yard with two walls")] {
            h.step(app, &Step::Click(format!("pane-world-properties>##{part}-field"), Button::Left)).unwrap();
            h.step(app, &Step::Type(words.into())).unwrap();
            h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
            frames(h, app, 4);
        }
        let facts = app.picture_facts().unwrap();
        assert!(facts.name.ends_with("Yard"), "{}", facts.name);
        assert!(facts.description.ends_with("A yard with two walls"), "{}", facts.description);
        app.dispatch(Action::Undo);
        assert!(!app.picture_facts().unwrap().description.contains("two walls"));
    });
}

#[test]
fn a_blank_level_name_can_be_corrected_in_properties() {
    world("world-properties-name-refusal", |h, app| {
        let form = app.session.form_defaults();
        app.save_map_package(&form);
        frames(h, app, 3);
        let before = app.picture_facts().unwrap().name;
        press(h, app, "pane-world-properties>##level-name-field");
        h.hold_command(true);
        h.step(app, &Step::Key(Key::A, 1)).unwrap();
        h.hold_command(false);
        h.step(app, &Step::Key(Key::Backspace, 1)).unwrap();
        h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
        frames(h, app, 3);
        assert_eq!(app.picture_facts().unwrap().name, before);

        h.step(app, &Step::Type("Courtyard".into())).unwrap();
        h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
        frames(h, app, 3);
        assert_eq!(app.picture_facts().unwrap().name, "Courtyard");
    });
}

#[test]
fn a_picked_piece_says_what_it_is_its_material_and_what_is_under_it() {
    world("world-properties-piece", |h, app| {
        let light = drawn("light", serde_json::json!({"definition": "objects\\lamp", "source": "effect"}));
        let decal = drawn("decal", serde_json::json!({"definition": "decals\\scorch"}));
        app.select_world_pick(decal, vec![light]);
        frames(h, app, 3);
        for part in ["###piece", "###piece-kind", "###piece-tag", "###piece-go"] {
            assert!(h.scene.find(&format!("pane-world-properties>{part}")).is_ok(), "{part}");
        }
        assert!(h.scene.find("pane-world-properties>###piece-geometry").is_err(), "a decal has no shape to change");
        press(h, app, "pane-world-properties>###piece-under-0");
        let picked = app.world_picked().expect("the one under it is picked");
        assert_eq!(picked.record.kind, "light");
        assert_eq!(picked.under.len(), 1, "and the first is under it");
        assert!(h.scene.find("pane-world-properties>###piece-made-by").is_ok());
        press(h, app, "pane-world-properties>###piece-go");
        assert_eq!(app.session.camera().target, [1.0, 2.0, 0.5]);
    });
}

#[test]
fn the_structure_is_worked_on_from_its_row_and_left_from_the_status_bar() {
    world("world-structure", |h, app| {
        press(h, app, "pane-world-level>###level-structure");
        assert!(app.world.structure);
        press(h, app, "##status-row>###world-structure");
        assert!(!app.world.structure);
        assert!(h.scene.find("##status-row>###world-structure").is_err());
    });
}

#[test]
fn the_ground_has_its_row_and_takes_its_tool() {
    world("world-ground-row", |h, app| {
        assert!(h.scene.find("pane-world-level>###ground").is_err(), "a level with no sheet has none");
        let sheet = ground_edit::Recipe { at: [-1, -1], blocks: [2, 3], z: 0.0, steps: Vec::new(), pools: Vec::new() };
        app.desk_mut().terrain_lay(sheet).unwrap();
        frames(h, app, 6);
        press(h, app, "pane-world-level>###ground");
        assert_eq!(app.world_tool(), WorldTool::Ground);
    });
}

#[test]
fn water_and_a_path_have_a_pane_and_no_window_over_the_picture() {
    world("world-water", |h, app| {
        press(h, app, "strip-world>##water");
        assert!(h.scene.find("win:pane-world-water").is_ok());
        for part in ["tools-world>Sheet###water-", "pane-world-water>###water-look-sea"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        // Remove, or the arrow it is behind when the bar has no room for it.
        assert!(["##water-delete", "##world-more"].iter().any(|part| h.scene.find(&format!("tools-world>{part}")).is_ok()));
        // Every tool of the bar is on its one line. One under it is seen and
        // takes no press.
        let bar = h.scene.windows.iter().find(|w| w.name == "###tools-world").expect("the World's bar").rect;
        for part in h.scene.items.iter().filter(|i| i.window == "###tools-world") {
            assert!(part.rect[1] >= bar[1] && part.rect[3] <= bar[3], "{} is at {:?}, off the bar at {bar:?}", part.label, part.rect);
        }
        app.desk_mut().water_add(None, [0.0, 0.0, 4.0, 2.0], 1.5, None, None).unwrap();
        frames(h, app, 2);
        assert_eq!(app.water.selected.as_deref(), Some("water-1"), "what water.add placed can be changed here too");
        press(h, app, "pane-world-water>###water-sheet-shape");
        for part in ["###water-height", "###water-go", "###water-name", "###water-size"] {
            assert!(h.scene.find(&format!("pane-world-water>{part}")).is_ok(), "{part}");
        }
        remove_water(h, app, |app| app.water.doc().surfaces.is_empty());
        press(h, app, "strip-world>##path");
        assert!(h.scene.find("win:pane-world-path").is_ok());
        assert!(h.scene.find("win:pane-world-water").is_err(), "the pane goes with its tool");
    });
}

#[test]
fn a_sheet_of_water_has_its_numbers_and_takes_a_look_from_its_picture() {
    // High enough for the whole pane to be there without scrolling.
    world_of([1440.0, 2800.0], "world-pool", |h, app| {
        press(h, app, "strip-world>##water");
        assert!(h.scene.find("pane-world-water>###water-height").is_err(), "nothing is picked");
        let shape = crate::app::pools::sheet([-4.0, -4.0, 0.0], [4.0, 4.0, 0.0]).unwrap();
        app.pool_new(shape).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find("pane-world-water>###water-size").is_err());
        water_tab(h, app, 1);
        for part in ["###water-name", "###water-height", "###water-size", "###water-flow"] {
            assert!(h.scene.find(&format!("pane-world-water>{part}")).is_ok(), "{part}");
        }
        water_tab(h, app, 2);
        for part in ["###water-fog", "###water-under", "###water-drown"] {
            assert!(h.scene.find(&format!("pane-world-water>{part}")).is_ok(), "{part}");
        }
        water_tab(h, app, 0);
        for part in ["###water-look-sea", "###water-strong", "###water-mix", "###water-colour", "###water-crests", "###water-look-new", "##water-whose-halo3"] {
            assert!(h.scene.find(&format!("pane-world-water>{part}")).is_ok(), "{part}");
        }
        press(h, app, "pane-world-water>##water-colour-lock");
        assert_eq!(app.water_look_locked(), [water_edit::Part::Colour]);
        press(h, app, "pane-world-water>##water-colour-lock");
        press(h, app, "pane-world-water>###water-look-sea");
        assert_eq!(app.pool().map(|b| b.look.as_str()), Some("sea"));
        press(h, app, "pane-world-water>###water-with-mood");
        assert!(!app.water_goes_with_mood());
        press(h, app, "pane-world-water>###water-look-new");
        assert_eq!(app.pool().map(|b| b.look.as_str()), Some("sea 2"), "its own, to change alone");
        remove_water(h, app, |app| app.pool().is_none());
        app.dispatch(Action::Undo);
        assert!(app.level_water().is_some_and(|w| w.bodies.len() == 1));
    });
}

/// Presses Remove on the Water tool's bar and has `gone` after it, or says
/// what the press met.
fn remove_water(h: &mut Headless, app: &mut App, gone: impl Fn(&App) -> bool) {
    let tool = "tools-world>##water-delete";
    let there = h.account(app, tool);
    press_tool(h, app, "##water-delete");
    let of = |app: &App| (app.pool().map(|b| b.id.clone()), app.water.selected.clone());
    assert!(gone(app), "{:?} is still picked. Before the press {there}\nafter it {}", of(app), h.account(app, tool));
}

/// Presses a tab of the Water pane: Look, Shape or Under it.
fn water_tab(h: &mut Headless, app: &mut App, n: usize) {
    press(h, app, &format!("pane-world-water>###water-tab-{n}"));
    frames(h, app, 2);
}

/// Presses a tab of the Sky pane.
fn sky_tab(h: &mut Headless, app: &mut App, tab: SkyTab) {
    let n = SkyTab::ALL.iter().position(|of| *of == tab).unwrap();
    press(h, app, &format!("pane-world-sky>###sky-tab-{n}"));
    assert_eq!(app.sky_list.tab, tab);
}

#[test]
fn a_level_gets_a_sky_a_day_and_fog_from_the_pane_and_undo_takes_each_back() {
    // High enough for the whole pane to be there without scrolling.
    world_of([1440.0, 2800.0], "world-sky", |h, app| {
        press(h, app, "strip-world>##sky");
        assert_eq!(app.sky_list.tab, SkyTab::Mood, "the whole look comes first");
        sky_tab(h, app, SkyTab::Weather);
        for part in ["pane-world-sky>###sky-weather-rain", "pane-world-sky>##sky-day-line", "pane-world-sky>###sky-hour", "tools-world>##sky-run"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        sky_tab(h, app, SkyTab::Sky);
        assert!(h.scene.find("pane-world-sky>###sky-layers").is_err(), "a level with no sky of its own has no parts of one");
        press(h, app, "pane-world-sky>###sky-start-golden-evening");
        let hour = |app: &App| app.level_sky().map(|s| s.day.hour(0.0));
        let evening = hour(app);
        sky_tab(h, app, SkyTab::Weather);
        press(h, app, "pane-world-sky>Dawn###sky-time-0");
        assert_eq!(hour(app), Some(6.5));
        app.dispatch(Action::Undo);
        frames(h, app, 2);
        assert_eq!(hour(app), evening, "Undo is the sky's while its tool is in hand");
        app.dispatch(Action::Redo);
        frames(h, app, 2);
        sky_tab(h, app, SkyTab::Sky);
        press(h, app, "pane-world-sky>###sky-drop");
        assert!(app.level_sky().is_none());
        app.dispatch(Action::Undo);
        assert_eq!(app.level_sky().map(|s| s.day.hour(0.0)), Some(6.5), "whole, as it was");
    });
}

#[test]
fn the_day_is_dragged_and_a_number_takes_keys_over_it() {
    world_of([1440.0, 2800.0], "world-day", |h, app| {
        press(h, app, "strip-world>##sky");
        sky_tab(h, app, SkyTab::Sky);
        press(h, app, "pane-world-sky>###sky-start-clear-day");
        sky_tab(h, app, SkyTab::Weather);
        // The middle of the line is noon.
        press(h, app, "pane-world-sky>##sky-day-line");
        let hour = |app: &App| app.level_sky().unwrap().day.hour(0.0);
        assert!((hour(app) - 12.0).abs() < 0.2, "{}", hour(app));
        sky_tab(h, app, SkyTab::Sky);
        press(h, app, "pane-world-sky>##sky-sun-glow-key");
        let keys = |app: &App| app.level_sky().unwrap().dials(0.0).into_iter().find(|d| d.name == "sun.glow").unwrap().keys.len();
        assert_eq!(keys(app), 1);
        sky_tab(h, app, SkyTab::Weather);
        press(h, app, "pane-world-sky>Night###sky-time-3");
        sky_tab(h, app, SkyTab::Sky);
        press(h, app, "pane-world-sky>##sky-sun-glow-key");
        assert_eq!(keys(app), 2, "another hour, another key");
        // The day under the picture is the Skybox's, with the horizon first.
        let horizon = |app: &App| app.level_sky().unwrap().dials(0.0).into_iter().filter(|d| d.name.starts_with("sky.") && !d.keys.is_empty()).count();
        let was = horizon(app);
        assert!(h.scene.find("win:pane-world-sky-day").is_err());
        sky_tab(h, app, SkyTab::Weather);
        press(h, app, "pane-world-sky>###sky-keyframes");
        press(h, app, "pane-world-sky-day>##day-key");
        assert!(horizon(app) > was, "its colours have a key at this hour");
        assert_eq!(keys(app), 2, "and nothing else has");
        press(h, app, "tools-world>##sky-run");
        assert!(matches!(app.level_sky().unwrap().day.clock, sky_edit::Clock::Runs { .. }));
        press(h, app, "tools-world>##sky-run");
        assert!(matches!(app.level_sky().unwrap().day.clock, sky_edit::Clock::Still { .. }), "it stops where it is");
    });
}

#[test]
fn a_level_gets_air_and_mist_from_the_fog_pane_and_undo_takes_each_back() {
    world_of([1440.0, 2600.0], "world-fog", |h, app| {
        app.edits_to_target();
        app.pairing.engine.lighting = Some(crate::play::engine::Lighting::Retail);
        // The Sky pane shows the way to it.
        press(h, app, "strip-world>##sky");
        sky_tab(h, app, SkyTab::Air);
        press(h, app, "pane-world-sky>###sky-fog-open");
        assert_eq!(app.world_tool(), WorldTool::Fog);
        let came = app.level_air();
        assert_eq!(came.whose, Whose::Level);
        press(h, app, "pane-world-fog>###fog-start-marsh");
        assert_eq!(app.level_air().whose, Whose::Document);
        let mist = app.level_mist().cloned().expect("a preset has both");
        for part in ["##fog-curve", "##fog-colours", "##fog-near-full", "###fog-height", "###fog-deep", "##fog-ground-options"] {
            assert!(h.scene.find(&format!("pane-world-fog>{part}")).is_ok(), "{part}");
        }
        press(h, app, "pane-world-fog>##fog-air-options");
        assert!(h.scene.find("###fog-sight").is_ok());
        h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find("pane-world-fog>###fog-glow").is_err(), "Retail draws none");
        app.dispatch(Action::Undo);
        frames(h, app, 2);
        assert_eq!((app.level_air(), app.level_mist()), (came, None), "one press is one step");
        press(h, app, "pane-world-fog>###fog-lay");
        assert!(app.level_mist().is_some_and(|m| *m != mist));
        press(h, app, "pane-world-fog>##fog-ground-options");
        press(h, app, "###fog-lift");
        assert!(app.level_mist().is_none());
    });
}

#[test]
fn mist_in_one_place_has_its_tools_its_row_and_its_numbers() {
    use crate::app::level_fog::FogView;
    use crate::app::mist_places::{Brush, Way, tests::pit};
    world_of([1440.0, 2600.0], "world-mist", |h, app| {
        // The World's bar fits whole controls and opens the others under its arrow.
        let with_tool = |h: &mut Headless, app: &mut App, id: &str, check: fn(&mut Headless, &mut App, &str)| {
            let on_bar = format!("tools-world>{id}");
            if h.scene.find(&on_bar).is_ok() {
                check(h, app, &on_bar);
            } else {
                press(h, app, "tools-world>##world-more");
                check(h, app, id);
                press(h, app, "win:tools-world@1,1");
            }
        };
        app.edits_to_target();
        app.pairing.engine.lighting = Some(crate::play::engine::Lighting::Retail);
        app.take_world_tool(WorldTool::Fog).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find("tools-world>##fog-box").is_err(), "none is drawn, so none is offered");
        pit(app);
        frames(h, app, 3);
        press(h, app, "tools-world>##fog-box");
        assert_eq!(app.fog.placing.way, Way::Box);
        press(h, app, "tools-world>##fog-thicken");
        assert_eq!(app.fog.placing.brush, Some(Brush::Thicken));
        with_tool(h, app, "##fog-size", |h, _, part| {
            assert!(h.scene.find(part).is_ok(), "the brush's size");
        });
        press(h, app, "tools-world>##fog-air-way");
        assert_eq!((app.fog.placing.way, app.fog.placing.brush), (Way::Air, None));
        for on in [FogView::Off, FogView::All] {
            with_tool(h, app, "##fog-off", press);
            assert_eq!(app.fog_view(), on);
        }

        let shape = content::fog_doc::Shape::Rectangle { at: [0.0; 2], size: [4.0; 2], turn: 0.0 };
        app.mist_new(shape, 0.0).unwrap();
        frames(h, app, 3);
        for part in ["###fog-place-mist-1", "###fog-floor", "###fog-ceiling", "###fog-place-sight", "###fog-edge", "###fog-glow", "##fog-place-options"] {
            assert!(h.scene.find(&format!("pane-world-fog>{part}")).is_ok(), "{part}");
        }
        assert!(h.scene.find("pane-world-fog>###fog-height").is_err(), "the level's mist has its own numbers");
        assert!(h.scene.find("pane-world-fog>##fog-add-mist").is_ok(), "the list's +");
        assert_eq!(app.fog.within, None);
        h.step(app, &Step::Move("pane-world-fog>###fog-place-sight".into())).unwrap();
        frames(h, app, 2);
        assert_eq!(app.fog.within, Some(app.placed_mist().unwrap().sight.at(12.0)), "the picture has a ring that wide");
        h.step(app, &Step::Move("pane-world-fog>###fog-edge".into())).unwrap();
        frames(h, app, 2);
        assert_eq!(app.fog.within, None);
        app.fog.placing.pick(None);
        press(h, app, "pane-world-level>###level-mist-mist-1");
        assert_eq!(app.placed_mist().map(|p| p.id.as_str()), Some("mist-1"), "its row in the level's tree picks it");
        press(h, app, "pane-world-fog-day>##day-key");
        assert!(app.placed_mist().unwrap().amount.is_keyed(), "all of the picked row has a key");
        app.dispatch(Action::Undo);
        // The row of the colour's day goes with its keys.
        frames(h, app, 2);
        assert!(!app.placed_mist().unwrap().colour.is_keyed(), "one press is one step");
        press(h, app, "pane-world-fog>##fog-place-options");
        press(h, app, "###fog-remove");
        assert!(app.placed_mists().is_empty());
        app.dispatch(Action::Undo);
        assert_eq!(app.placed_mists().len(), 1);
    });
}

#[test]
fn what_is_put_in_the_sky_is_picked_and_can_go_behind_the_next() {
    world_of([1440.0, 2800.0], "world-sky-layers", |h, app| {
        press(h, app, "strip-world>##sky");
        sky_tab(h, app, SkyTab::Sky);
        press(h, app, "pane-world-sky>###sky-start-night-under-the-ring");
        let names = |app: &App| app.level_sky().unwrap().layers.iter().map(|l| l.id.clone()).collect::<Vec<_>>();
        let was = names(app);
        press(h, app, "pane-world-sky>###sky-layer-moon");
        assert!(h.scene.find("pane-world-sky>###sky-place").is_ok(), "a moon's own numbers");
        press(h, app, "pane-world-sky>###sky-further");
        let at = |names: &[String]| names.iter().position(|n| n == "moon").unwrap();
        assert_eq!(at(&names(app)) + 1, at(&was));
        press(h, app, "pane-world-sky>###sky-layer-remove");
        assert_eq!(names(app).len() + 1, was.len());
    });
}

const SKY: &str = "pane-world-sky";

#[test]
fn a_level_with_no_sky_of_its_own_has_the_parts_it_was_made_with() {
    world_of([1440.0, 2800.0], "world-sky-made-with", |h, app| {
        press(h, app, "strip-world>##sky");
        let there = |h: &Headless, part: &str| h.scene.find(&format!("{SKY}>###{part}")).is_ok();
        assert!(!there(h, "sky-far"));
        sky_tab(h, app, SkyTab::Sky);
        for part in ["sky-sun", "sky-far", "sky-world", "sky-night", "sky-looks"] {
            assert!(there(h, part), "{part}");
        }
        sky_tab(h, app, SkyTab::Air);
        for part in ["sky-fog", "sky-air", "sky-eye"] {
            assert!(there(h, part), "{part}");
        }
        sky_tab(h, app, SkyTab::Sky);
        assert!(!there(h, "sky-layers") && !there(h, "sky-save"), "nothing is changed yet");
        press(h, app, "pane-world-sky>###sky-skybox");
        assert_eq!(app.front_page(), crate::app::shell::Page::Sky, "the whole sky has a page of its own");
        app.open_world().unwrap();
        frames(h, app, 3);
        press(h, app, "pane-world-sky>###sky-start-clear-day");
        assert!(there(h, "sky-layers") && !there(h, "sky-far") && there(h, "sky-night"), "the night is over any sky");
        sky_tab(h, app, SkyTab::Air);
        assert!(there(h, "sky-air") && there(h, "sky-wind"));
        sky_tab(h, app, SkyTab::Clouds);
        assert!(there(h, "clouds-ready-cumulus") && there(h, "clouds-shape"), "a sky of its own has the same Clouds tab");
    });
}

#[test]
fn a_level_is_given_clouds_and_a_ready_made_sky_from_the_pane() {
    use crate::app::{clouds, clouds_style};
    world_of([1440.0, 2800.0], "world-sky-clouds", |h, app| {
        let dir = Temp::new("world-sky-clouds-package");
        let package = dir.0.join("sky");
        std::fs::create_dir_all(package.join("tags")).unwrap();
        std::fs::write(package.join("package.toml"), "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n").unwrap();
        app.pairing.engine.sky_package = Some(package);
        press(h, app, "strip-world>##sky");
        sky_tab(h, app, SkyTab::Clouds);
        assert!(h.scene.find("pane-world-sky>##clouds-cover").is_err(), "there are none to change");
        press(h, app, "pane-world-sky>###clouds-ready-cumulus");
        for band in ["clouds-beside", "clouds-day"] {
            press(h, app, &format!("pane-world-sky>###{band}"));
        }
        for part in ["###clouds-was", "###clouds-is", "###clouds-ready-torn", "###clouds-hour-0", "##clouds-cover", "###clouds-save"] {
            assert!(h.scene.find(&format!("{SKY}>{part}")).is_ok(), "{part}");
        }
        let now = |app: &mut App| {
            let tag = clouds::find(app).unwrap();
            clouds::now(app, &tag).unwrap()
        };
        press(h, app, "pane-world-sky>###clouds-ready-torn");
        assert_eq!(clouds_style::matching(&now(app)), Some("torn"));
        press(h, app, "pane-world-sky>###clouds-back");
        assert_ne!(clouds_style::matching(&now(app)), Some("torn"), "they are as they were saved");
        press(h, app, "pane-world-sky>###clouds-hour-5");
        assert_eq!(app.pairing.environment.hour, 18.5);
    });
}

#[test]
fn the_night_is_changed_put_back_and_reverted_from_the_pane() {
    world_of([1440.0, 2800.0], "world-sky-night", |h, app| {
        press(h, app, "strip-world>##sky");
        sky_tab(h, app, SkyTab::Sky);
        press(h, app, "pane-world-sky>###sky-night");
        let night = |app: &App| app.pairing.environment.draft.night.clone();
        press(h, app, "pane-world-sky>##sky-moon.on");
        assert_eq!(night(app).get("moon.on"), Some(&0.0));
        assert!(h.scene.find("pane-world-sky>###sky-save").is_ok(), "it is not saved");
        press(h, app, "pane-world-sky>###sky-night-back");
        assert!(night(app).is_empty());
        press(h, app, "pane-world-sky>##sky-moon.on");
        press(h, app, "pane-world-sky>###sky-revert");
        assert!(night(app).is_empty() && !app.pairing.environment.any_unsaved());
        assert!(h.scene.find("pane-world-sky>###sky-save").is_err());
    });
}

#[test]
fn a_part_that_is_asked_for_opens_in_the_tool_that_has_it() {
    world_of([1440.0, 2800.0], "world-part-asked", |h, app| {
        app.env_tab_show("world").unwrap();
        frames(h, app, 4);
        assert_eq!(app.world_tool(), WorldTool::Sky);
        assert!(h.scene.find("pane-world-sky>###sky-world-add").is_ok(), "its band is open");
        assert_eq!(app.env_tab.want, None, "it is asked for once");
        app.env_tab_show("more").unwrap();
        frames(h, app, 4);
        assert_eq!(app.world_tool(), WorldTool::Light);
        assert!(h.scene.find("pane-world-light>###light-rest").is_ok());
        assert_eq!(app.env_tab.want, None);
        press(h, app, "pane-world-light>###light-compare");
        assert!(h.scene.find("pane-world-light>###light-bake-several").is_ok(), "more levels than one are baked from any");
        assert!(h.scene.find("pane-world-light>###light-keep").is_ok(), "a band opens with a press");
        h.step(app, &Step::Key(Key::Backslash, 1)).unwrap();
        assert!(app.pairing.light_tools.on_b, "the key goes to the other look");
        h.step(app, &Step::Key(Key::Backslash, 1)).unwrap();
        assert!(!app.pairing.light_tools.on_b);
    });
}

const PROPERTIES: &str = "pane-world-properties";

/// A map that New map made is open, with a tower in it.
fn with_a_tower(h: &mut Headless, app: &mut App) {
    let dir = app.structure_package_dir("yard").unwrap();
    let sources = dir.join("sources/yard");
    std::fs::create_dir_all(&sources).unwrap();
    std::fs::write(dir.join("report.json"), r#"{"kind":"multiplayer"}"#).unwrap();
    let placed = "format = 1\n\n[[placed]]\nid = 1\nkey = \"tower\"\nat = [10.0, 2.0, 0.5]\nturn = 90.0\n\n\
        [[structure]]\nkey = \"tower\"\nname = \"Tower\"\nlevel = \"invented\"\nstyle = \"human\"\nkind = \"tower\"\n\
        ground = 0.0\ncut = [{ rooms = [3] }]\n";
    std::fs::write(sources.join("placed.toml"), placed).unwrap();
    app.open_package_for_test("yard");
    frames(h, app, 3);
}

#[test]
fn a_structure_is_picked_by_its_row_and_worked_on_in_the_same_pane() {
    world("world-structures", |h, app| {
        with_a_tower(h, app);
        press(h, app, "pane-world-level>###structure-1");
        assert_eq!(app.session.selected_stood().map(|s| s.id), Some(1));
        for part in ["###structure", "###structure-at", "###structure-turn", "###structure-go", "###structure-build"] {
            assert!(h.scene.find(&format!("{PROPERTIES}>{part}")).is_ok(), "{part}");
        }
        let stands = |app: &App| app.session.stood().iter().map(|s| (s.id, s.position)).collect::<Vec<_>>();
        type_in(h, app, "##structure-at-0", "12");
        assert_eq!(stands(app), [(1, [12.0, 2.0, 0.5])]);
        assert!(!app.structure_dragged(), "it is let go");
        app.dispatch(Action::Undo);
        assert_eq!(stands(app), [(1, [10.0, 2.0, 0.5])], "one step of Undo");
        press(h, app, &format!("{PROPERTIES}>###structure-delete"));
        assert!(stands(app).is_empty());
        assert!(h.scene.find("pane-world-level>###structure-1").is_err());
    });
}

/// Sliced from the pane, moved apart in Properties, and joined again.
#[test]
fn a_thing_is_sliced_and_its_open_edge_is_bridged_from_the_panes() {
    use crate::app::standing::tests::hall;
    world("world-slice", |h, app| {
        with_a_tower(h, app);
        app.stand_handmade("Hall", &hall(0.0)).unwrap();
        app.shapes_are_read(&[2]).unwrap();
        frames(h, app, 3);
        app.take_world_tool(WorldTool::Slice).unwrap();
        frames(h, app, 3);
        for part in ["###slice", "###slice-turn", "###slice-tilt", "###slice-moved", "###slice-upright", "###slice-everything", "###slice-front", "###slice-behind"] {
            assert!(h.scene.find(&format!("pane-world-slice>{part}")).is_ok(), "{part}");
        }
        assert_eq!(app.session.stood().len(), 2, "nothing is cut yet");
        press(h, app, "pane-world-slice>###slice-go");
        assert_eq!(app.session.stood().len(), 3);
        assert_eq!(app.world_tool(), WorldTool::Move);
        app.shapes_are_read(&[2, 3]).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find(&format!("{PROPERTIES}>###edges")).is_ok());
        assert!(h.scene.find(&format!("{PROPERTIES}>###edge-0-act")).is_err(), "they meet where they were cut");

        let x = app.session.selected_stood().unwrap().position[0];
        type_in(h, app, "##structure-at-0", &format!("{}", x + 3.0));
        frames(h, app, 3);
        press(h, app, &format!("{PROPERTIES}>###edge-0-act"));
        assert!(app.standing.joining().is_some());
        assert_eq!(app.session.stood().len(), 3, "it is only shown");
        assert!(h.scene.find(&format!("{PROPERTIES}>###join-size")).is_ok());
        press(h, app, &format!("{PROPERTIES}>###join-keep"));
        assert_eq!(app.session.stood().len(), 4);
        assert!(app.standing.joining().is_none());
        app.shapes_are_read(&[4]).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find(&format!("{PROPERTIES}>###edge-0-act")).is_err(), "the bridge shuts it");
    });
}

/// The pane at the states of its drawing, stood in for: nobody is asked.
#[test]
fn join_goes_from_two_areas_to_one_kept_thing_in_its_pane() {
    use crate::api::tour_state::join::{State, set};
    let at = |h: &mut Headless, app: &mut App, state: State| {
        app.assistant_open();
        app.assistant.links = state.links();
        set(app, state).unwrap();
        frames(h, app, 4);
    };
    let there = |h: &Headless, part: &str| h.scene.find(&format!("pane-world-join>{part}")).is_ok();
    world("world-join", |h, app| {
        with_a_tower(h, app);
        at(h, app, State::Picking);
        assert!(there(h, "###join-first") && !there(h, "###join-make"), "there is nothing to ask about yet");
        at(h, app, State::Nobody);
        assert!(there(h, "###join-straight") && there(h, "###join-nobody") && !there(h, "###join-make"));
        press(h, app, "pane-world-join>###join-straight");
        assert!(there(h, "###join-keep") && app.join_shown().is_some());
        press(h, app, "pane-world-join>###join-leave");
        assert!(there(h, "###join-straight") && app.join_shown().is_none());

        at(h, app, State::Words);
        assert!(there(h, "###join-asks") && there(h, "###join-along") && there(h, "###join-who"));
        at(h, app, State::Options);
        let (stood, shown) = (app.session.stood().len(), app.join.work.shown());
        press(h, app, "pane-world-join>##join-options-next");
        assert_eq!(app.join.work.shown(), shown + 1);
        press(h, app, "pane-world-join>###join-keep");
        assert_eq!((app.session.stood().len(), app.world_tool()), (stood + 1, WorldTool::Select));
        assert!(h.scene.find(&format!("{PROPERTIES}>###joined")).is_ok(), "Properties says what it was made of");
    });
}

/// Escape leaves a thing whole and takes Select.
#[test]
fn a_cut_is_left_with_escape_and_the_thing_is_whole() {
    use crate::app::standing::tests::hall;
    world("world-slice-left", |h, app| {
        with_a_tower(h, app);
        app.stand_handmade("Hall", &hall(0.0)).unwrap();
        app.shapes_are_read(&[2]).unwrap();
        app.take_world_tool(WorldTool::Slice).unwrap();
        frames(h, app, 3);
        press(h, app, "pane-world-slice>###slice-leave");
        assert_eq!((app.world_tool(), app.session.stood().len()), (WorldTool::Select, 2));
        app.take_world_tool(WorldTool::Slice).unwrap();
        app.dispatch(Action::SelectStructure(None));
        frames(h, app, 3);
        assert!(h.scene.find("pane-world-slice>###slice-front").is_err(), "there is nothing to cut");
    });
}

#[test]
fn a_map_with_edits_is_asked_to_be_saved_over_the_picture() {
    world("world-structures-save", |h, app| {
        with_a_tower(h, app);
        let (kind, index) = (BlockKind::Weapons, 0);
        app.session.apply(scenario_edit::Command::set(kind, index, "position", scenario_edit::Value::Vec3([1.0, 2.0, 3.0]))).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find("screen-world>###world-structures-act").is_err(), "no structure waits");
        app.dispatch(Action::SelectStructure(Some(1)));
        app.dispatch(Action::Duplicate);
        frames(h, app, 3);
        assert!(h.scene.find("screen-world>###world-structures-act").is_ok());
        assert!(h.scene.find(&format!("{PROPERTIES}>###structure-save")).is_ok());
        press(h, app, "screen-world>##world-structures-close");
        assert!(h.scene.find("screen-world>###world-structures-act").is_err());
    });
}

/// Types a replacement from the number's single-click editing face.
pub(super) fn type_in(h: &mut Headless, app: &mut App, id: &str, words: &str) {
    press(h, app, &format!("{PROPERTIES}>{id}-press"));
    h.step(app, &Step::Type(words.into())).unwrap();
    h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
    frames(h, app, 3);
}

fn position(app: &App, kind: BlockKind, index: usize) -> [f32; 3] {
    app.session.scenario().unwrap().get(kind, index, "position").unwrap().as_vec3().unwrap()
}

#[test]
fn an_item_shares_its_display_name_and_has_one_heading_when_level() {
    world("world-item-fields", |h, app| {
        let block = BlockKind::NetgameEquipment;
        app.dispatch(Action::Select(Some((block, 0))));
        app.dispatch(Action::SetField { block, index: 0, field: "orientation".into(), value: scenario_edit::Value::Vec3([1.0, 0.0, 0.0]), merge: None });
        frames(h, app, 4);
        let y = |id| h.scene.find(&format!("{PROPERTIES}>{id}")).unwrap().0[1];
        assert!(y("##properties-copy") < y("##placed-search"));
        assert!(y("##placed-search") < y("##placed-name"));
        assert!(y("###placed-item") < y("###placed-type"));
        assert!(y("##placed-orientation-2") < y("##placed-ground"));
        assert!(y("##placed-respawn-time") < y("###placed-respawn-mode"));
        assert!(y("###placed-respawn-mode") < y("##placed-abandon-limit"));
        assert!(h.scene.find("##placed-orientation-1").is_err());
        assert!(h.scene.find("###placed-go").is_err());
        let before = parts::called(app, block, 0);
        assert_eq!(before.1, "Weapon that comes back");
        assert!(!before.0.contains('#'));
        press(h, app, "pane-world-properties>##placed-name");
        h.step(app, &Step::Type("courtyard_weapon".into())).unwrap();
        h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
        frames(h, app, 3);
        assert_eq!(parts::selected(app).unwrap().0, "courtyard_weapon");
        assert_eq!(items::names(app, app.session.scenario().unwrap(), block)[0], "courtyard_weapon");
    });
}

#[test]
fn an_item_appears_in_the_kinds_ticked_once_its_slots_can_hold_them() {
    // High enough for the whole pane to be there without scrolling.
    world_of([1440.0, 1800.0], "world-item-games", |h, app| {
        const SLOTS: [&str; 4] = ["game type 1", "game type 2", "game type 3", "game type 4"];
        let block = BlockKind::NetgameEquipment;
        let slots = |app: &App| SLOTS.map(|f| app.session.scenario().unwrap().get(block, 0, f).unwrap().as_int().unwrap());
        for field in SLOTS {
            app.dispatch(Action::SetField { block, index: 0, field: field.into(), value: scenario_edit::Value::Int(12), merge: None });
        }
        app.dispatch(Action::Select(Some((block, 0))));
        frames(h, app, 4);
        let shown = |h: &Headless, id: &str| h.scene.find(&format!("{PROPERTIES}>{id}")).is_ok();
        assert!(!shown(h, "##placed-games-2"), "every game needs no list");
        press(h, app, &format!("{PROPERTIES}>##placed-games-only"));
        assert!(shown(h, "Slayer###placed-games-2-name-0"), "the game types are under their kind");
        press(h, app, &format!("{PROPERTIES}>##placed-games-7"));
        assert_eq!(slots(app), [12; 4], "five kinds do not go in four slots");
        press(h, app, &format!("{PROPERTIES}>##placed-games-8"));
        let mut now = slots(app);
        now.sort_unstable();
        assert_eq!(now, [0, 1, 2, 3]);
        app.dispatch(Action::Undo);
        frames(h, app, 3);
        assert_eq!(slots(app), [12; 4], "one step");
    });
}

#[test]
fn a_placement_shows_its_own_rows_and_its_mark_puts_a_value_back() {
    world("world-placed", |h, app| {
        app.dispatch(Action::Select(Some((BlockKind::NetgameFlags, 0))));
        frames(h, app, 3);
        for part in ["###placed", "###placed-type", "###placed-team", "###placed-position", "###placed-facing", "##placed-tools", "##properties-copy", "##properties-paste", "##properties-lock", "##properties-text"] {
            assert!(h.scene.find(&format!("{PROPERTIES}>{part}")).is_ok(), "{part}");
        }
        let top = |id| h.scene.find(&format!("{PROPERTIES}>{id}")).unwrap().0[1];
        assert!(top("##properties-copy") < top("##placed-search"));
        assert!(top("##placed-search") < top("###placed"));
        press(h, app, "##placed-tools");
        for item in ["###placed-go", "###placed-delete", "##placed-next", "###placed-steer", "###placed-drop", "###placed-face"] {
            assert!(h.scene.find(item).is_ok(), "{item}");
        }
        h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
        frames(h, app, 3);
        let was = position(app, BlockKind::NetgameFlags, 0);
        type_in(h, app, "##placed-position-2", "7.5");
        assert_eq!(position(app, BlockKind::NetgameFlags, 0), [was[0], was[1], 7.5]);
        press(h, app, &format!("{PROPERTIES}>##placed-position-mark"));
        assert_eq!(position(app, BlockKind::NetgameFlags, 0), was);
    });
}

#[test]
fn placement_search_finds_a_field_without_its_neighbours() {
    world("world-placed-search", |h, app| {
        app.dispatch(Action::Select(Some((BlockKind::NetgameFlags, 0))));
        frames(h, app, 3);
        press(h, app, &format!("{PROPERTIES}>##placed-search"));
        h.step(app, &Step::Type("position".into())).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find(&format!("{PROPERTIES}>###placed-position")).is_ok());
        assert!(h.scene.find(&format!("{PROPERTIES}>###placed-facing")).is_err());
    });
}

#[test]
fn a_value_the_game_changed_is_taken_or_sent_again() {
    world("world-placed-conflict", |h, app| {
        let row = serde_json::json!({
            "target": {"block": "netgame_flags", "index": 0},
            "field": "position", "at": 0x7b, "conflict": true, "why": "the game changed the field"
        });
        for (kind, marked) in [(BlockKind::NetgameFlags, true), (BlockKind::StartingLocations, false)] {
            app.dispatch(Action::Select(Some((kind, 0))));
            frames(h, app, 3);
            // The link lists what waits afresh after a selection, and keeps
            // its list until something changes: the conflict goes in then.
            *app.pairing.pending = vec![row.clone()];
            frames(h, app, 3);
            assert_eq!(*app.pairing.pending, [row.clone()], "the conflict stands");
            for part in ["###take-7b", "###overwrite-7b"] {
                assert_eq!(h.scene.find(&format!("{PROPERTIES}>{part}")).is_ok(), marked, "{kind:?} {part}");
            }
        }
    });
}

#[test]
fn the_sky_and_the_levels_shape_name_the_tool_that_has_them() {
    world("world-seen", |h, app| {
        app.pairing.environment.picked = Some(SkyPick::Sun);
        frames(h, app, 3);
        press(h, app, &format!("{PROPERTIES}>###sky-take"));
        assert_eq!(app.world_tool(), WorldTool::Sky);
        // A placement picked after it is what Properties is about.
        app.pairing.environment.picked = None;
        app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
        app.take_world_tool(WorldTool::Select).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find(&format!("{PROPERTIES}>###sky-take")).is_err());
        assert!(h.scene.find(&format!("{PROPERTIES}>###placed")).is_ok());
    });
}

#[test]
fn several_say_where_they_differ_and_a_typed_value_goes_to_them_all() {
    world("world-placed-many", |h, app| {
        let two = [(BlockKind::Weapons, 0), (BlockKind::Weapons, 1)];
        app.dispatch(Action::SelectMany(two.to_vec()));
        frames(h, app, 3);
        press(h, app, "##placed-tools");
        assert!(h.scene.find("##placed-next").is_err(), "several have no next one");
        h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
        frames(h, app, 3);
        let before = two.map(|(k, i)| position(app, k, i));
        type_in(h, app, "##placed-position-2", "4");
        let after = two.map(|(k, i)| position(app, k, i));
        for (was, now) in before.iter().zip(&after) {
            assert_eq!(*now, [was[0], was[1], 4.0], "the one axis, of each");
        }
        app.dispatch(Action::Undo);
        assert_eq!(two.map(|(k, i)| position(app, k, i)), before, "one step of Undo");
    });
}

#[test]
fn the_named_trigger_jumps_to_the_event_that_uses_it() {
    use crate::app::events::EventAction;
    use ::rules::events::{Action as Does, Audience, Event, Trigger, Who};
    world("world-volume-event", |h, app| {
        let map = app.data_root().join("yard.map");
        std::fs::create_dir_all(app.data_root()).unwrap();
        std::fs::write(&map, scenario_edit::fixture::fixture_with_named_volumes()).unwrap();
        app.dispatch(Action::OpenSource(map));
        frames(h, app, 4);
        app.event_apply(EventAction::Start).unwrap();
        let event = Event::new("arrival", Trigger::Enters { area: "yard".into(), who: Who::Players },
            vec![Does::Message { to: Audience::All, text: "Welcome".into() }]);
        app.event_apply(EventAction::Add { name: None, event: Some(Box::new(event)) }).unwrap();
        app.event_apply(EventAction::Select(None)).unwrap();
        let index = app.session.volumes().unwrap().triggers.iter().position(|v| v.name.as_deref() == Some("yard")).unwrap();
        app.dispatch(Action::SelectVolume(Some(index)));
        frames(h, app, 3);
        press(h, app, &format!("{PROPERTIES}>###volume-event-0"));
        assert_eq!(app.events.selected, Some(0));
        assert_eq!(app.world_tool(), WorldTool::Event);
        assert!(h.scene.find("pane-world-event>###event-area").is_ok());
    });
}

#[test]
fn a_volume_is_worked_on_in_the_same_pane() {
    world("world-volume", |h, app| {
        let map = app.data_root().join("volumes.map");
        std::fs::create_dir_all(app.data_root()).unwrap();
        std::fs::write(&map, scenario_edit::fixture::fixture_with_volumes_at_end()).unwrap();
        app.dispatch(Action::OpenSource(map));
        frames(h, app, 4);
        app.dispatch(Action::SelectVolume(Some(0)));
        frames(h, app, 3);
        assert_eq!(app.session.selected_volume(), Some(0));
        for part in ["###volume", "###volume-middle", "###volume-size", "###volume-go", "###volume-delete", "###volume-uses", "###volume-find-events"] {
            assert!(h.scene.find(&format!("{PROPERTIES}>{part}")).is_ok(), "{part}");
        }
        let size = |app: &App| app.session.volumes().unwrap().triggers[0].frame.size;
        let was = size(app);
        type_in(h, app, "##volume-size-2", "3");
        let now = size(app);
        assert!((now[2] - 3.0).abs() < 1e-3 && (now[0] - was[0]).abs() < 1e-3, "{now:?}");
        press(h, app, &format!("{PROPERTIES}>###volume-edit-faces"));
        press(h, app, &format!("{PROPERTIES}>##volume-distance-press"));
        h.step(app, &Step::Type("0.5".into())).unwrap();
        h.step(app, &Step::Key(Key::Tab, 1)).unwrap();
        press(h, app, &format!("{PROPERTIES}>###volume-move-face"));
        let after = size(app);
        assert!((after.iter().sum::<f32>() - now.iter().sum::<f32>() - 0.5).abs() < 1e-3);
        app.dispatch(Action::Undo);
        frames(h, app, 3);
        assert_eq!(size(app), now);
        assert!(h.scene.find(&format!("{PROPERTIES}>###volume-keep-opposite")).is_ok());
    });
}

/// A floor under the level, and its first weapon in hand.
fn with_a_weapon(h: &mut Headless, app: &mut App) {
    use scenario_edit::geometry::Tri;
    let (at, n) = (|x: f32, y: f32| [x, y, 0.0], [0.0, 0.0, 1.0]);
    app.dispatch(Action::SetAllowGrowth(true));
    app.session.set_world_for_tests(vec![
        Tri { p: [at(-1e2, -1e2), at(1e2, -1e2), at(1e2, 1e2)], n },
        Tri { p: [at(-1e2, -1e2), at(1e2, 1e2), at(-1e2, 1e2)], n },
    ]);
    app.sync_tags();
    let tag = app.session.scenario().unwrap().block(BlockKind::Weapons).palette[0].id;
    let name = app.tags.tags().iter().find(|t| t.id == tag).unwrap().name.clone();
    app.world.piece = Some(format!("tag:weap:{name}"));
    press(h, app, "strip-world>##place");
}

const PLACE: &str = "pane-world-place";

#[test]
fn places_pane_says_what_is_in_hand_and_a_scatter_keeps_its_own_ways() {
    world("world-place-pane", |h, app| {
        press(h, app, "strip-world>##place");
        assert!(h.scene.find(&format!("{PLACE}>###place-none")).is_ok(), "nothing is in hand");
        press(h, app, "strip-world>##select");
        with_a_weapon(h, app);
        for part in ["###place-piece", "###place-triangles", "###place-lands", "###place-differs", "###place-have", "###place-xbox"] {
            assert!(h.scene.find(&format!("{PLACE}>{part}")).is_ok(), "{part}");
        }
        assert!(h.scene.find(&format!("{PLACE}>###place-lay")).is_err(), "one at a press has no area");
        assert!(h.scene.find(&format!("{PLACE}>###place-launcher")).is_err(), "no selected launcher");
        // How far one leans is a share of the slope; a scatter's is on or off.
        press(h, app, &format!("{PLACE}>##place-slope-press"));
        h.step(app, &Step::Type("50".into())).unwrap();
        h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
        frames(h, app, 3);
        assert!(app.tool_options.snap_normal && (app.tool_options.lean - 0.5).abs() < 1e-3);
        press(h, app, "tools-world>##place-scatter");
        assert!(app.place_scatters() && !h.studio.viewport.tool_armed(), "a drag draws: a press puts nothing down");
        assert!(!app.place_tools.scatter.spec.align, "a scatter has its own");
        press(h, app, "tools-world>##place-one");
        assert!(!app.place_scatters() && h.studio.viewport.tool_armed());
    });
}

#[test]
fn a_scatter_is_placed_from_the_pane_and_goes_with_its_tool() {
    world("world-place-scatter", |h, app| {
        with_a_weapon(h, app);
        press(h, app, "tools-world>##place-scatter");
        let count = |app: &App| app.session.scenario().unwrap().block(BlockKind::Weapons).len();
        let before = count(app);
        press(h, app, &format!("{PLACE}>###place-lay"));
        assert_eq!(count(app), before, "no area is drawn");
        let tool = &mut app.place_tools.scatter;
        tool.region = Some(crate::viewport::scatter::Region::Box { min: [-20.0, -20.0, -2.0], max: [20.0, 20.0, 6.0] });
        tool.count = 4;
        frames(h, app, 2);
        press(h, app, &format!("{PLACE}>###place-lay"));
        assert_eq!(count(app), before + 4);
        assert!(app.place_scatters(), "the next area can be drawn at once");
        press(h, app, "strip-world>##select");
        assert!(!app.place_tools.scatter.armed, "put away with its tool");
    });
}

#[test]
fn along_a_path_takes_the_path_tool_with_the_piece_and_one_comes_back() {
    world("world-place-along", |h, app| {
        with_a_weapon(h, app);
        press(h, app, "tools-world>##place-along");
        assert_eq!(app.world_tool(), WorldTool::Path);
        assert_eq!(app.path_tool.doc.pieces[0].block, BlockKind::Weapons);
        press(h, app, "tools-world>##place-one");
        assert_eq!(app.world_tool(), WorldTool::Place);
        assert!(h.studio.viewport.tool_armed());
    });
}

#[test]
fn a_path_is_placed_changed_and_taken_out_from_its_pane() {
    const PATH: &str = "pane-world-path";
    world("world-path-pane", |h, app| {
        with_a_weapon(h, app);
        press(h, app, "tools-world>##place-along");
        let weapons = |app: &App| app.session.scenario().unwrap().block(BlockKind::Weapons).len();
        let before = weapons(app);
        assert!(h.scene.find(&format!("{PATH}>###path-point-split")).is_err(), "no point is picked");
        assert!(h.scene.find(&format!("{PATH}>###path-place")).is_err(), "draw at least two points first");
        assert!(app.path_tool.placed().is_empty(), "there is nothing to place yet");
        app.path_tool.push_point([0.0, 0.0, 0.0]);
        app.desk_mut().path_settle();
        app.path_tool.push_point([6.0, 0.0, 0.0]);
        app.desk_mut().path_settle();
        frames(h, app, 3);
        app.dispatch(Action::Undo);
        assert_eq!(app.path_tool.doc.recipe.points.len(), 1);
        app.dispatch(Action::Redo);
        assert_eq!(app.path_tool.doc.recipe.points.len(), 2);
        app.path_tool.point = Some(0);
        frames(h, app, 3);
        assert!(h.scene.find(&format!("{PATH}>###path-point-split")).is_ok());
        press(h, app, &format!("{PATH}>###path-place"));
        assert_eq!(app.path_tool.placed().len(), 1);
        let placed = weapons(app);
        assert!(placed > before);
        press(h, app, "tools-world>##path-new");
        assert!(app.path_tool.id.is_none());
        let id = app.path_tool.placed()[0].id.clone();
        h.studio.shell.reveal(app, "level");
        app.filter = id.clone();
        frames(h, app, 3);
        press(h, app, &format!("pane-world-level>###path-row-{id}"));
        assert_eq!(app.path_tool.id.as_deref(), Some(id.as_str()));
        // Upright is one step of Undo, and is written at once.
        press(h, app, &format!("{PATH}>###path-align"));
        press(h, app, "###menu-path-align-1");
        assert_eq!(app.path_tool.doc.recipe.align, path_array::Align::Upright);
        assert!(!app.path_tool.dirty, "it is written");
        press(h, app, &format!("{PATH}>###path-remove"));
        assert_eq!((app.path_tool.placed().len(), weapons(app)), (0, before));
    });
}

#[test]
fn a_piece_of_the_library_is_a_card_that_is_taken_with_a_press() {
    use level_palettes::{Catalogue, Evidence, Kind};
    world("world-pieces-cards", |h, app| {
        let rock = Evidence { model: true, extents: Some([2.0; 3]), radius: 2.0, ..Evidence::new(Kind::Scenery, "scen", "objects\\test\\rock", "one") };
        let names = |paths: &[String]| vec!["rock".to_owned(); paths.len()];
        let all = Catalogue::build(vec![rock], Vec::new(), &[], &names);
        let place = all.entries[0].place;
        let level_palettes::Place::Palette(palette) = place else { panic!("a rock is sorted: {place:?}") };
        let folder = app.data_root().join("studio");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("palettes.json"), serde_json::to_vec(&all).unwrap()).unwrap();
        press(h, app, "strip-world>##place");
        press(h, app, &format!("pane-world-library>###{}", palette.key()));
        let card = format!("pane-world-library>###{}-tag:scen:objects\\test\\rock", palette.key());
        let (at, _) = h.scene.find(&card).unwrap_or_else(|e| panic!("{e:?}"));
        assert!((at[3] - at[1] - crate::ui::kit::card::PLACE[1]).abs() <= 1.0, "68 point picture with its name and source");
        press(h, app, &card);
        assert_eq!(app.world.piece.as_deref(), Some("tag:scen:objects\\test\\rock"));
    });
}

#[test]
fn inspecting_a_structure_before_drop_does_not_change_the_map() {
    use structure_pack::{Index, Recipes, pack::{FOLDER, Row, Summary}};
    world("structure-inspect", |h, app| {
        let recipe = Recipes::built_in().unwrap().structures.remove(0);
        let key = recipe.key.clone();
        let summary = Summary {
            recipe, from: "Yard".into(), size: [1.0; 3], triangles: 12, objects: 0,
            holes_closed: 0, holes_left: 2, joints: 0, rims: 0, solid_faces: 6, ladders: 0,
            open: 0.0, open_objects: 0, things: vec![], parted: 0, missing: vec![],
        };
        let dir = app.data_root().join(FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        let mut index = Index::default();
        index.structures.push(Row { summary, pictures: vec![] });
        level_read::pack::finish(&dir, &index).unwrap();
        press(h, app, "strip-world>##place");
        press(h, app, "pane-world-library>###structures");
        let (rect, _) = h.scene.find(&format!("pane-world-library>###structures-{key}")).unwrap();
        assert_eq!(rect[3] - rect[1], size::PLACE_PICTURE);
        press(h, app, &format!("pane-world-library>###structures-{key}"));
        assert_eq!(app.structure_shelf.picked.as_ref(), Some(&key));
        assert!(app.session.stood().is_empty());
        assert!(h.scene.find("pane-world-properties>###stand-source").is_ok());
        assert!(h.scene.find("pane-world-properties>##structure-at-0").is_ok());
        assert!(h.scene.find("pane-world-properties>##structure-turn").is_ok());
        assert!(app.frame.panes.rect("matching-doorways").is_none());
        press(h, app, "pane-world-properties>###close-source");
        assert!(app.structure_shelf.picked.is_none());
        assert!(h.scene.find("pane-world-properties>###stand-source").is_err());
    });
}

#[test]
fn matching_doorways_follow_the_cut_without_placing_it() {
    use structure_pack::{Index, Joint, JointKind, Kind, Recipes, pack::{FOLDER, Row, Summary}};
    world("structure-joins", |h, app| {
        let mut index = Index::default();
        let mut recipe = Recipes::built_in().unwrap().structures.remove(0);
        for (key, kind) in [("walkway", Kind::Bridge), ("tower", Kind::Tower), ("base", Kind::Base)] {
            recipe.key = key.to_owned();
            recipe.name = key.to_owned();
            recipe.kind = kind;
            let summary = Summary {
                recipe: recipe.clone(), from: "Yard".into(), size: [1.0; 3], triangles: 12, objects: 0,
                holes_closed: 0, holes_left: 0, joints: 1, rims: 0, solid_faces: 6, ladders: 0,
                open: 0.0, open_objects: 0, things: vec![], parted: 0, missing: vec![],
            };
            index.structures.push(Row { summary, pictures: vec![] });
        }
        let dir = app.data_root().join(FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        level_read::pack::finish(&dir, &index).unwrap();
        app.structure_shelf().unwrap().unwrap();
        for (key, width) in [("walkway", 1.0), ("tower", 1.0), ("base", 2.0)] {
            let door = Joint { name: "doorway-1".into(), kind: JointKind::Doorway, at: [0.0; 3],
                out: [1.0, 0.0, 0.0], size: [width, 1.5], edges: vec![] };
            app.structure_shelf.ends.insert(key.to_owned(), Some(vec![door]));
        }
        app.take_world_tool(WorldTool::Place).unwrap();
        app.structure_shelf.picked = Some("walkway".into());
        frames(h, app, 5);
        assert!(h.scene.find("pane-world-properties>###source-match").is_ok());
        assert!(h.scene.find("pane-world-matching-doorways>###match-0-base-0").is_err());
        press(h, app, "pane-world-matching-doorways>###match-0-tower-0");
        assert_eq!(app.structure_shelf.picked.as_deref(), Some("tower"));
        assert!(!app.structure_shelf.loose, "a matching doorway snaps until it is turned off");
        press(h, app, "pane-world-properties>###snap-source");
        assert!(app.structure_shelf.loose);
        assert!(h.scene.find("pane-world-library>###structures-tower").is_ok());
        press(h, app, "pane-world-library>###structures-back");
        assert!(app.structure_shelf.picked.is_none());
        assert!(app.frame.panes.rect("matching-doorways").is_none());
        assert!(app.session.stood().is_empty());
    });
}

#[test]
fn going_between_the_librarys_sides_moves_nothing_over_its_list() {
    world("world-library-sides", |h, app| {
        press(h, app, "strip-world>##place");
        let mut first = None;
        for side in [0, 1, 2, 0, 2, 1] {
            press(h, app, &format!("pane-world-library>###library-side-{side}"));
            frames(h, app, 3);
            let at = |part: &str| h.scene.find(&format!("pane-world-library>{part}")).unwrap_or_else(|why| panic!("side {side}: {why}")).0;
            let search = if side == 0 { "##library-pieces-find" } else { "##library-text-here" };
            let now = [at("###library-side-0"), at("###library-side-1"), at("###library-side-2"), at("##library-filter"), at(search)];
            assert_eq!(*first.get_or_insert(now), now, "side {side}");
            let pane = app.frame.panes.rect("library").expect("the Library is open");
            assert_eq!(now[0][0] - pane[0], pane[0] + pane[2] - now[3][2], "as much room at the right as at the left");
            assert_eq!(now[0][0], now[4][0], "the sides start where the search under them does");
        }
    });
}

#[test]
fn the_library_lists_another_game_and_says_what_is_missing() {
    world("world-other-games", |h, app| {
        let discs = app.data_root().join("discs");
        std::fs::create_dir_all(&discs).unwrap();
        let store = app.tags_root().join("halo1");
        std::fs::create_dir_all(store.join("levels")).unwrap();
        std::fs::write(store.join("index"), "weap\thalo1\\weapons\\pistol\\pistol\t00\tdisc\tbloodgulch\t61\t-\n").unwrap();
        std::fs::write(
            store.join("levels/bloodgulch.toml"),
            "stem = \"bloodgulch\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"halo1\"\nscenario = 'scnr:halo1\\levels\\test\\bloodgulch\\bloodgulch'\n",
        )
        .unwrap();
        app.set_content_for_shot(crate::app::content_sources::Found::for_test(discs, Default::default(), Vec::new()));
        app.edits_to_target();
        press(h, app, "strip-world>##place");
        let pick = |h: &mut Headless, app: &mut App, n: usize| {
            press(h, app, "pane-world-library>##library-filter");
            press(h, app, &format!("###menu-library-game-{n}"));
            app.other_games_wait_for_test();
            frames(h, app, 3);
        };
        press(h, app, "pane-world-library>##library-filter");
        press(h, app, "###menu-library-game-here");
        assert!(h.studio.pieces.this_level);
        pick(h, app, 1);
        press(h, app, "pane-world-library>###weapons");
        press(h, app, "pane-world-library>###tag:weap:halo1\\weapons\\pistol\\pistol");
        assert_eq!(app.world.piece.as_deref(), Some("tag:weap:halo1\\weapons\\pistol\\pistol"));
        assert_eq!(app.world_tool(), WorldTool::Place);
        pick(h, app, 2);
        assert!(h.scene.find("pane-world-library>###other-again").is_ok(), "there is no Halo 3, and a way to look again");
        assert!(h.scene.find("pane-world-library>###weapons").is_err());
        pick(h, app, 0);
        assert!(!h.studio.pieces.this_level);
        assert!(h.scene.find("pane-world-library>###new-entries").is_ok(), "Halo 2's own again");
    });
}

const LAMP: &str = r"ligh:objects\test\kit";
const LIGHT: &str = "pane-world-light";

/// `test` with Light in hand over a level that has one light tag and no light.
fn lit(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 2800.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let map = dir.map("example");
    std::fs::write(&map, scenario_edit::fixture::fixture_with_spare(*b"ligh")).unwrap();
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    app.dispatch(Action::OpenSource(map));
    app.dispatch(Action::Select(None));
    frames(&mut h, &mut app, 4);
    press(&mut h, &mut app, "strip-world>##light");
    test(&mut h, &mut app);
}

#[test]
fn the_light_pane_is_of_the_next_light_until_one_is_picked() {
    lit("world-light", |h, app| {
        for part in ["tools-world>Point###light-kind-0", "tools-world>Spot###light-kind-1", "pane-world-light>###light-like"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        press(h, app, "tools-world>Spot###light-kind-1");
        assert!(app.lighting_tool.next.spot);

        // The level is in no package, so what a press puts down is one it has.
        assert!(app.light_lay([1.0, 2.0, 0.0], [0.0, 0.0, -1.0]).is_err());
        app.lighting_tool.next.like = Some(LAMP.to_owned());
        app.light_lay([1.0, 2.0, 0.0], [0.0, 0.0, -1.0]).unwrap();
        frames(h, app, 3);
        assert_eq!(app.light_picked().map(|r| r.id.as_str()), Some("placed:0"));
        let bake = crate::app::lighting::Bake::Baked;
        app.light_edit("placed:0", &crate::app::lighting::Edit { bake: Some(bake), ..Default::default() }, false);
        frames(h, app, 3);
        for part in ["###light-tag", "###light-pattern", "###light-lights", "###light-flicker", "###light-flare-tag", "###light-baked", "###light-used"] {
            assert!(h.scene.find(&format!("{LIGHT}>{part}")).is_ok(), "{part}");
        }
        assert!(h.scene.find(&format!("{LIGHT}>###light-like")).is_err(), "the next light waits until none is picked");
        press(h, app, "tools-world>Point###light-kind-0");
        assert!(app.light_picked().is_none() && h.scene.find(&format!("{LIGHT}>###light-like")).is_ok());
    });
}

#[test]
fn a_light_is_picked_from_the_list_copied_and_taken_away() {
    lit("world-light-list", |h, app| {
        crate::app::lighting::add(app, LAMP, [0.0, 0.0, 2.0]).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find(&format!("{LIGHT}>###lights-placed:0")).is_err());
        press(h, app, &format!("{LIGHT}>###light-more"));
        press(h, app, &format!("{LIGHT}>###light-all"));
        press(h, app, &format!("{LIGHT}>###lights-placed:0"));
        assert_eq!(app.session.selected(), Some((BlockKind::LightFixtures, 0)), "it is selected in the level too");
        press_tool(h, app, "##light-copy");
        assert_eq!(app.lighting_tool.selected.as_deref(), Some("placed:1"));
        press(h, app, &format!("{LIGHT}>###light-used"));
        assert!(h.scene.find(&format!("{LIGHT}>###light-user-placed:0")).is_ok(), "both are said to use the tag");
        press_tool(h, app, "##light-delete");
        assert_eq!((app.lighting_tool.rows.iter().filter(|r| r.placement.is_some()).count(), app.lighting_tool.selected.as_deref()), (1, None));
        // A kind of light folds away.
        press(h, app, &format!("{LIGHT}>###lights-placed"));
        assert!(h.scene.find(&format!("{LIGHT}>###lights-placed:0")).is_err());
    });
}

#[test]
fn the_playtest_pane_checks_the_level_and_leads_to_the_matches() {
    // High enough for what the check finds and Map Review under it.
    world_of([1440.0, 2800.0], "world-playtest", |h, app| {
        app.choose_level_tab(LevelTab::Playtest);
        frames(h, app, 4);
        // The check comes by itself in a moment, and its rows move the rest.
        app.recheck_readiness();
        app.want_bot_nav();
        app.wait_bot_nav();
        frames(h, app, 3);
        assert!(app.readiness.report.is_some(), "it is checked");
        assert!(h.scene.find("pane-world-playtest>##playtest-check").is_ok());
        press(h, app, "pane-world-playtest>###playtest-review");
        assert!(app.map_review.open, "Map Review opens in it");
        press(h, app, "pane-world-playtest>##playtest-physics");
        assert!(h.scene.find("win:pane-world-physics").is_ok(), "it has a pane of its own");
        press(h, app, "pane-world-physics>##aside-leave");
        assert!(!app.physics_lab.open);
        assert!(h.scene.find("win:pane-world-playtest").is_ok(), "the pane it was opened from is in front again");
        press(h, app, "pane-world-playtest>##playtest-spots");
        assert_eq!(app.training.view, crate::app::training::View::Superbounce);
        assert!(h.scene.find("win:screen-training").is_ok());
    });
}

#[test]
fn the_levels_picture_is_framed_in_the_world_and_escape_puts_the_frame_away() {
    world("world-picture", |h, app| {
        let form = app.session.form_defaults();
        app.save_map_package(&form);
        frames(h, app, 3);
        press(h, app, "tools-world>###world-view");
        press(h, app, "###menu-view-picture");
        frames(h, app, 3);
        assert!(app.map_picture.framing());
        for part in ["##aside-leave", "###picture-use", "###picture-file", "###picture-back", "###picture-none", "###picture-game", "###picture-words"] {
            assert!(h.scene.find(&format!("pane-world-picture>{part}")).is_ok(), "{part}");
        }
        // The frame first, then the tool.
        app.dispatch(Action::StepOut);
        frames(h, app, 3);
        assert!(!app.map_picture.framing() && app.map_picture.open());
        assert!(h.scene.find("pane-world-picture>###picture-frame").is_ok(), "the way to bring it back");
        press(h, app, "pane-world-picture>###picture-frame");
        assert!(app.map_picture.framing());
        press(h, app, "pane-world-picture>##aside-leave");
        assert!(h.scene.find("win:pane-world-picture").is_err() && !app.map_picture.framing());
    });
}

#[test]
fn a_level_with_nowhere_to_keep_a_picture_says_so() {
    world("world-picture-none", |h, app| {
        // The invented map is a file with no main menu beside it.
        app.dispatch(Action::LevelPicture);
        frames(h, app, 3);
        assert!(h.scene.find("win:pane-world-picture").is_err() && !app.map_picture.open());
    });
}

#[test]
fn a_place_typed_in_the_status_bar_is_gone_to() {
    world("world-go", |h, app| {
        let looks = app.session.camera().yaw;
        press(h, app, "##status-row>###world-at");
        h.step(app, &Step::Type("12.5, -3, 4".into())).unwrap();
        h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
        frames(h, app, 3);
        assert_eq!(app.session.camera().target, [12.5, -3.0, 4.0]);
        assert_eq!(app.session.camera().yaw, looks, "the view keeps the way it looks");
        assert!(h.scene.find("###world-go").is_err(), "the box closes");
        // Two numbers are no place.
        press(h, app, "##status-row>###world-at");
        h.step(app, &Step::Type("1 2".into())).unwrap();
        h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
        frames(h, app, 3);
        assert_eq!(app.session.camera().target, [12.5, -3.0, 4.0]);
        assert!(h.scene.find("###world-go").is_ok(), "it stays until there is a place");
    });
}

/// Decal and Sound stand at the end of the strip. One picked in the pane is
/// in hand for every press, and its tool stays in hand.
#[test]
fn a_decal_is_picked_at_the_right_and_goes_down_where_the_picture_is_pressed() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new("world-decal");
    let map = dir.0.join("marked.map");
    std::fs::write(&map, scenario_edit::fixture::fixture_with_decals().0).unwrap();
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    app.dispatch(Action::OpenSource(map));
    frames(&mut h, &mut app, 4);

    press(&mut h, &mut app, "strip-world>##decal");
    assert_eq!(app.world_tool(), WorldTool::Decal);
    assert!(!h.studio.viewport.tool_armed(), "none is picked yet");
    press(&mut h, &mut app, r"pane-world-decals>###tag:deca:invented\mark");
    assert_eq!(h.studio.viewport.placing_tag.as_deref(), Some(r"tag:deca:invented\mark"));
    assert_eq!(app.world_tool(), WorldTool::Decal, "what it armed is its own, not Place's");

    press(&mut h, &mut app, "strip-world>##sound");
    assert_eq!(app.world_tool(), WorldTool::Sound);
    assert!(!h.studio.viewport.tool_armed(), "a decal is no sound");
    h.studio.viewport.arm_place(BlockKind::Scenery, None);
    frames(&mut h, &mut app, 2);
    assert_eq!(app.world_tool(), WorldTool::Place, "what a menu arms takes Place");
}

#[test]
fn the_sky_before_is_in_the_picture_while_the_button_is_down() {
    world_of([1440.0, 2800.0], "world-sky-before", |h, app| {
        // A look sets the air too, which a level saved to a package keeps.
        app.edits_to_target();
        press(h, app, "strip-world>##sky");
        sky_tab(h, app, SkyTab::Weather);
        press(h, app, "pane-world-sky>###sky-weather-rain");
        press(h, app, "pane-world-sky>###sky-weather-storm");
        let storm = app.level_sky().cloned();
        h.step(app, &Step::Move("tools-world>##sky-before".into())).unwrap();
        h.step(app, &Step::Down).unwrap();
        let asked = app.sky_asked().expect("the sky before is shown");
        assert_eq!(sky_weather::now(&asked, app.sky_hour()).weather, sky_weather::Weather::Rain);
        h.step(app, &Step::Up).unwrap();
        assert_eq!(app.level_sky().cloned(), storm, "the level keeps its own");
    });
}

#[test]
fn a_mood_card_sets_the_whole_look_in_one_step_and_the_level_names_it() {
    world_of([1440.0, 2800.0], "world-mood", |h, app| {
        // A look sets the air too, which a level saved to a package keeps.
        app.edits_to_target();
        press(h, app, "strip-world>##sky");
        let grade = app.pairing.environment.draft.grade;
        press(h, app, "pane-world-sky>###sky-mood-golden-hour");
        assert_eq!(app.mood_said().as_deref(), Some("Golden hour"));
        let golden = app.level_sky().cloned();
        for part in ["###sky-mood-strong", "###sky-mood-row-fog", "###sky-mood-row-temperature", "###sky-mood-none"] {
            assert!(h.scene.find(&format!("{SKY}>{part}")).is_ok(), "{part}");
        }
        press(h, app, "pane-world-sky>##sky-mood-row-wind-lock");
        assert_eq!(app.mood_locked(), [level_mood::Row::Wind]);
        // A card that is pointed at is only looked at.
        h.step(app, &Step::Move("pane-world-sky>###sky-mood-winter".into())).unwrap();
        frames(h, app, 2);
        assert_eq!(app.level_sky().cloned(), golden);
        press(h, app, "pane-world-sky>###sky-mood-big-storm");
        assert_eq!(app.level_sky().unwrap().wind.speed, golden.as_ref().unwrap().wind.speed, "a locked row stays");
        press(h, app, "pane-world-sky>##sky-undo");
        assert_eq!((app.level_sky().cloned(), app.mood_said().as_deref()), (golden, Some("Golden hour")));
        press(h, app, "pane-world-sky>##sky-undo");
        assert!(app.mood_locked().is_empty(), "the lock was a step of its own");
        press(h, app, "pane-world-sky>##sky-undo");
        assert_eq!((app.level_sky(), app.mood_said(), app.pairing.environment.draft.grade), (None, None, grade));
    });
}

#[test]
fn a_mood_is_kept_as_ones_own_named_and_given_away() {
    world_of([1440.0, 2800.0], "world-mood-own", |h, app| {
        // A look sets the air too, which a level saved to a package keeps.
        app.edits_to_target();
        press(h, app, "strip-world>##sky");
        press(h, app, "pane-world-sky>###sky-mood-golden-hour");
        press(h, app, "pane-world-sky>###sky-mood-keep");
        frames(h, app, 2);
        assert_eq!(app.moods_own()[0].name, "My mood");
        for part in ["###sky-mood-my-1", "###sky-mood-name-my-1"] {
            assert!(h.scene.find(&format!("{SKY}>{part}")).is_ok(), "{part}");
        }
        press(h, app, "pane-world-sky>###sky-mood-my-1");
        assert_eq!(app.mood_said().as_deref(), Some("My mood"));
        press(h, app, "pane-world-sky>##sky-mood-name-my-1-gone");
        assert!(app.moods_own().is_empty());
        assert_eq!(app.mood_said().as_deref(), Some("My mood"), "the level keeps it");
        press(h, app, "pane-world-sky>###sky-mood-give");
        assert_eq!(app.mood_giving(), Some("My mood"));
    });
}

#[test]
fn a_weather_card_sets_all_of_the_sky_in_one_step_and_a_locked_row_stays() {
    world_of([1440.0, 2800.0], "world-weather", |h, app| {
        // A look sets the air too, which a level saved to a package keeps.
        app.edits_to_target();
        press(h, app, "strip-world>##sky");
        sky_tab(h, app, SkyTab::Weather);
        press(h, app, "pane-world-sky>###sky-weather-rain");
        let rain = app.level_sky().cloned().expect("the level has a sky of its own");
        assert_eq!(app.weather_now().unwrap().weather, sky_weather::Weather::Rain);
        for part in ["###sky-weather-clouds", "###sky-sun-strength", "###sky-wind-speed", "###sky-rain-amount", "###sky-lightning-often"] {
            assert!(h.scene.find(&format!("{SKY}>{part}")).is_ok(), "{part}");
        }
        // A card that is pointed at is only looked at.
        h.step(app, &Step::Move("pane-world-sky>###sky-weather-snow".into())).unwrap();
        frames(h, app, 2);
        assert_eq!(app.level_sky(), Some(&rain));
        app.weather_lock(sky_weather::Row::Wind, true);
        press(h, app, "pane-world-sky>###sky-weather-storm");
        let storm = app.level_sky().unwrap();
        assert_eq!(storm.wind, rain.wind, "a locked row stays");
        assert_ne!(storm.weather, rain.weather);
        for part in ["###sky-lightning-strength", "###sky-lightning-near", "###sky-lightning-far", "###sky-thunder"] {
            assert!(h.scene.find(&format!("{SKY}>{part}")).is_ok(), "{part}");
        }
        press(h, app, "pane-world-sky>##sky-undo");
        assert_eq!(app.level_sky(), Some(&rain), "one pick is one step");
        press(h, app, "pane-world-sky>###sky-weather-ash");
        assert_eq!(app.weather_now().unwrap().weather, sky_weather::Weather::Ash);
        for part in ["###sky-ash-amount", "###sky-ash-speed"] {
            assert!(h.scene.find(&format!("{SKY}>{part}")).is_ok(), "{part}");
        }
    });
}
