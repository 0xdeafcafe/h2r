//! The Geometry tool in the World, over the invented textured level: one
//! room, a floor of two faces. What an operation does to a level is
//! `api/tests/bsp_whole_tests.rs`'s and `geometry-edit`'s.
use std::time::Duration;

use dear_imgui_rs::{Condition, Key};
use geometry_edit::mesh_edit::seal::Seal;
use scenario_edit::fixture;

use super::form::{does, icon};
use super::*;
use crate::app::bsp_areas::AreaMode;
use crate::app::bsp_whole::WholeSelect;
use crate::app::level_tab::LevelTab;
use crate::app::shell_tests::Temp;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use crate::ui::screens::world::tests::window;
use crate::viewport::{GizmoSurface, ViewportView};

fn level(t: &Temp) -> App {
    let map = t.0.join("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_level()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(map));
    app
}

/// The level with the tool in hand and its geometry open: it is read on a
/// thread of its own.
fn tool(app: &mut App) -> Headless {
    let mut h = window(app, WorldTool::Geometry);
    for _ in 0..1_000 {
        if app.bsp.whole.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        h.frame(app, 1.0 / 60.0).unwrap();
    }
    assert!(app.bsp.whole.is_some(), "the level opens with the tool");
    h.step(app, &Step::Wait(3)).unwrap();
    h
}

fn click(h: &mut Headless, app: &mut App, target: &str) {
    h.step(app, &Step::Click(target.into(), Button::Left)).unwrap_or_else(|e| panic!("{target}: {e}"));
    h.step(app, &Step::Wait(3)).unwrap();
}

fn bar_tool(h: &mut Headless, app: &mut App, id: &str, check: fn(&mut Headless, &mut App, &str)) {
    let on_bar = format!("tools-world>{id}");
    if h.scene.find(&on_bar).is_ok() {
        check(h, app, &on_bar);
    } else {
        click(h, app, "tools-world>##world-more");
        check(h, app, id);
        // Close the overflow before looking for a tool on the toolbar again.
        if h.scene.find(id).is_ok() {
            click(h, app, "win:tools-world@1,1");
        }
    }
}

/// `a` as a call makes it: what it has to read is read where it is.
fn act(app: &mut App, a: WholeAction) {
    app.reads_for_call(false, |app| app.perform(whole(a), false)).unwrap();
}

#[test]
fn the_tool_opens_the_level_with_operations_in_the_toolbar() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("geometry-hand-open");
    let mut app = level(&t);
    let mut h = tool(&mut app);
    assert_eq!(app.level_tab(), Some(LevelTab::Geometry));
    for op in [BuildOp::Pull, BuildOp::Inset] {
        assert!(h.scene.find(&format!("tools-world>###{}", op.id())).is_ok());
        assert!(h.scene.find(&format!("pane-world-geometry>###{}", op.id())).is_err());
    }
    assert!(h.scene.find("pane-world-geometry>###geometry-do").is_err(), "Pull out has one launcher");
    for section in ["geometry-op", "geometry-surface", "geometry-room", "geometry-limits"] {
        assert!(h.scene.find(&format!("pane-world-geometry>###{section}")).is_ok());
    }
    // Another tool closes nothing that was changed, and brings its own pane.
    click(&mut h, &mut app, "strip-world>##move");
    assert_eq!((app.world_tool(), app.level_tab()), (WorldTool::Move, Some(LevelTab::Outliner)));
    assert!(h.scene.find("tools-world>###pull").is_err());
}

/// Light was in hand when a call opened the level's shape: the next picture
/// took Light again, and closed it.
#[test]
fn a_shape_opened_by_a_call_stays_open_over_another_tools_tab() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("geometry-hand-call");
    let mut app = level(&t);
    let mut h = window(&mut app, WorldTool::Light);
    assert_eq!(app.level_tab(), Some(LevelTab::Lighting));
    act(&mut app, WholeAction::Open { tag: None, instances: false });
    h.step(&mut app, &Step::Wait(3)).unwrap();
    assert!(app.bsp.whole.is_some());
    assert_eq!((app.world_tool(), app.level_tab()), (WorldTool::Geometry, Some(LevelTab::Geometry)));
}

#[test]
fn the_bar_changes_what_a_click_and_a_drag_take() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("geometry-hand-bar");
    let mut app = level(&t);
    let mut h = tool(&mut app);
    let mode = |app: &mut App| app.whole_status().unwrap().mode;
    click(&mut h, &mut app, "tools-world>###geometry-pick-3");
    assert!(app.bsp.build.piece);
    assert!(h.scene.find("pane-world-geometry>###geometry-rest").is_ok(), "Piece opens the cutting tools");
    assert!(h.scene.find("tools-world>###geometry-piece-own").is_ok());
    let top = |id: &str| h.scene.find(&format!("pane-world-geometry>###{id}")).unwrap().0[1];
    assert!(top("geometry-piece") < top("geometry-move-cut"));
    assert!(top("geometry-move-cut") < top("geometry-limits"));
    let rect = |id: &str| h.scene.find(&format!("pane-world-geometry>###{id}")).unwrap().0;
    let [take, move_it, copy] = ["geometry-rest", "geometry-piece-move", "geometry-piece-copy"].map(rect);
    assert_eq!(move_it[1], copy[1], "the two commands share a line");
    assert_eq!(take[2], copy[2], "the action groups share a right edge");
    assert!(move_it[0] < take[0], "the commands can use the space beneath the property names");
    assert!(h.scene.find("pane-world-geometry>###geometry-surface").is_err());
    assert_eq!(mode(&mut app), Some(SelectMode::Face), "a piece is faces");
    click(&mut h, &mut app, "tools-world>###geometry-pick-1");
    assert!(!app.bsp.build.piece);
    assert_eq!(mode(&mut app), Some(SelectMode::Edge));
    click(&mut h, &mut app, "tools-world>###geometry-pick-2");
    let (room, mesh) = app.desk().whole_meshes().into_iter().next().unwrap();
    let face = mesh.face_ids().next().unwrap();
    let centre = mesh.face_center(face);
    let normal = mesh.face_normal(face);
    act(&mut app, WholeAction::Pick {
        origin: std::array::from_fn(|i| centre[i] + normal[i]),
        dir: normal.map(|v| -v),
        extend: false,
        mode: None,
    });
    assert!(app.modeling.session.mesh(room).unwrap().selection().faces().eq([face]));
    bar_tool(&mut h, &mut app, "##geometry-lasso", click);
    assert_eq!(app.bsp.whole_tools.select, SelectTool::Lasso);
    assert!(app.bsp.whole_tools.soft, "a move is soft until it is said not to be");
    bar_tool(&mut h, &mut app, "##geometry-reach", |h, _, id| {
        assert!(h.scene.find(id).is_ok(), "how far it reaches comes with it");
    });
    bar_tool(&mut h, &mut app, "##geometry-soft", click);
    assert!(!app.bsp.whole_tools.soft);
    assert!(h.scene.find("tools-world>##geometry-reach").is_err(), "and goes with it");
}

#[test]
fn an_operation_is_tried_kept_as_one_step_and_put_back_by_undo() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("geometry-hand-try");
    let mut app = level(&t);
    let mut h = tool(&mut app);
    let faces = |app: &mut App| app.whole_status().unwrap().faces;
    // A level opens on its corners, and an inset is of faces.
    click(&mut h, &mut app, "tools-world>###geometry-pick-2");
    act(&mut app, WholeAction::Select(WholeSelect::All));
    h.step(&mut app, &Step::Wait(2)).unwrap();
    let before = faces(&mut app);
    click(&mut h, &mut app, "tools-world>###inset");
    assert_eq!(app.desk().whole_trying().map(|t| t.op), Some(BuildOp::Inset));
    click(&mut h, &mut app, "pane-world-geometry>###geometry-put-back");
    assert!(app.desk().whole_trying().is_none());
    assert_eq!(faces(&mut app), before);
    click(&mut h, &mut app, "tools-world>###inset");
    click(&mut h, &mut app, "pane-world-geometry>###geometry-keep-it");
    assert!(app.desk().whole_trying().is_none());
    assert!(faces(&mut app) > before);
    assert!(app.can_undo() && !app.edit_steps(true, 1).is_empty());
    h.hold(Key::ModCtrl, true);
    h.step(&mut app, &Step::Key(Key::Z, 1)).unwrap();
    h.hold(Key::ModCtrl, false);
    assert_eq!(faces(&mut app), before, "one step");
    assert!(app.can_redo() && !app.edit_steps(false, 1).is_empty());
}

#[test]
fn escape_puts_the_tool_away_and_the_level_keeps_its_edits() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("geometry-hand-away");
    let mut app = level(&t);
    let mut h = tool(&mut app);
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    h.step(&mut app, &Step::Wait(3)).unwrap();
    assert_eq!((app.world_tool(), app.areas.mode), (WorldTool::Select, AreaMode::Objects));
    assert_ne!(app.level_tab(), Some(LevelTab::Geometry));
}

#[test]
fn with_no_level_open_the_pane_says_so_and_the_hint_what_to_do() {
    let app = App::new();
    let hand = Geometry::default();
    assert!(hand.status(&app).hint.is_empty(), "the pane owns the open action");
    assert!(hand.status(&app).cells.is_empty());
    assert_eq!(hand.facts(&app), None);
}

#[test]
fn the_facts_and_the_hint_follow_the_selection_and_the_checks_what_is_open() {
    let t = Temp::new("geometry-hand-facts");
    let mut app = level(&t);

    act(&mut app, WholeAction::Open { tag: None, instances: false });
    let mut hand = Geometry::default();
    hand.now.read(&mut app);
    assert_eq!(hand.facts(&app), Some(("".into(), "Closed   Collision in step".into())));
    assert!(hand.status(&app).hint.starts_with("Click the level"));
    assert!(hand.now.off(BuildOp::Inset).is_some(), "nothing is selected to work on");
    assert!(hand.now.save_off.is_some(), "and nothing was changed to save");
    act(&mut app, WholeAction::Select(WholeSelect::All));
    hand.now.read(&mut app);
    assert!(hand.now.has_faces, "all corners also select their faces for materials");
    assert!(hand.now.off(BuildOp::Pull).is_some());
    act(&mut app, WholeAction::Select(WholeSelect::Room(0)));
    hand.now.read(&mut app);
    assert_eq!(hand.facts(&app).unwrap().0, "2 faces");
    assert_eq!((hand.now.off(BuildOp::Inset), hand.now.rooms.clone()), (None, vec![0]));
    assert_eq!(hand.now.materials.iter().map(|m| m.1).sum::<usize>(), 2);
}

/// Everything the tools over the picture had is in the World's own strip and
/// bar, and a press on Select puts the tool away as Escape does.
#[test]
fn the_strip_and_the_bar_have_every_tool_and_the_way_out() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("geometry-hand-out");
    let mut app = level(&t);
    let mut h = tool(&mut app);
    let handles = [("geometry-turn", GizmoOp::Rotate), ("geometry-size", GizmoOp::Scale), ("geometry-move", GizmoOp::Translate)];
    for (part, op) in handles {
        bar_tool(&mut h, &mut app, &format!("##{part}"), click);
        assert_eq!((h.studio.viewport.op, app.world_tool()), (op, WorldTool::Geometry), "{part}");
    }
    click(&mut h, &mut app, "strip-world>##select");
    assert_eq!((app.world_tool(), app.areas.mode), (WorldTool::Select, AreaMode::Objects));
}

/// The chip at the foot of the picture is the one line that says what is
/// picked: of the whole level, or of one area a call opened on its own.
#[test]
fn the_chip_names_the_one_area_that_is_picked() {
    let t = Temp::new("geometry-hand-area");
    let mut app = level(&t);
    let target = app.bsp_groups()[0].clusters[0].target;
    let mut hand = Geometry::default();
    hand.now.read(&mut app);
    assert_eq!(hand.facts(&app), None, "nothing is picked");
    app.areas.selected = Some(target);
    let (name, kind) = hand.facts(&app).unwrap();
    assert_eq!(Some(&name), app.areas.chip(target).as_ref());
    assert!(name.starts_with("Cluster 0"), "{name}");
    assert_eq!(kind, app.desk().geometry_kind(target).label());
    // With the whole level open, what is picked of it.
    act(&mut app, WholeAction::Open { tag: None, instances: false });
    app.areas.selected = Some(target);
    hand.now.read(&mut app);
    assert_eq!(hand.facts(&app).unwrap().0, "", "a BSP total belongs in Limits");
}

#[test]
fn every_operation_has_a_picture_and_says_what_it_does() {
    for (n, op) in BuildOp::ALL.into_iter().enumerate() {
        assert!(BuildOp::ALL[..n].iter().all(|o| icon(*o) != icon(op) && does(*o) != does(op)), "{op:?}");
        assert!(!does(op).is_empty() && !does(op).ends_with('.'), "{op:?}");
    }
}

#[test]
fn whether_the_game_takes_it_is_said_in_words() {
    let edge = [[0.0; 3], [1.0, 0.0, 0.0]];
    let mut health = Health::default();
    assert_eq!(sealed(&health), "Closed");
    health.seal = Seal { open: vec![edge], ..Seal::default() };
    assert_eq!(sealed(&health), "1 open edge");
    health.seal.non_manifold.push(edge);
    assert_eq!(sealed(&health), "2 open edges");
    assert_eq!(collision(CollisionState::InStep { removed: 2, added: 3 }), "Collision in step");
    assert_eq!(collision(CollisionState::Stale), "Collision is behind");
    assert_eq!((count(1, "face", "faces"), count(14_622, "face", "faces")), ("1 face".into(), "14,622 faces".into()));
}

#[test]
fn the_limits_use_the_open_bsp_and_refresh_when_its_scope_changes() {
    let t = Temp::new("geometry-bsp-limits");
    let mut app = level(&t);
    let tag = app.bsp_groups()[0].tag;
    act(&mut app, WholeAction::Open { tag: Some(tag), instances: false });
    let mut now = Now::default();
    now.read(&mut app);

    let limits = form::limit_rows(now.health.as_ref().unwrap());
    assert_eq!(now.status.as_ref().unwrap().tag, tag);
    assert_eq!(limits.map(|(_, name, _, _)| name), ["Faces", "Rooms", "Openings"]);
    assert_eq!(limits[1].3.used, 1);
    assert_eq!(limits[2].3.used, 1, "the fixture's single portal");

    // Reopening a BSP with placed pieces changes scope even if the mesh
    // revision is identical. Selection and material data must be read again.
    now.materials.clear();
    act(&mut app, WholeAction::Open { tag: Some(tag), instances: true });
    now.read(&mut app);
    assert!(now.status.as_ref().unwrap().instances);
    assert_eq!(now.materials.iter().map(|(_, faces)| faces).sum::<usize>(), 2);
    assert_eq!(form::limit_rows(now.health.as_ref().unwrap()), limits);
}

#[test]
fn sliding_the_texture_keeps_its_size_and_turn() {
    let MeshOp::UvTransform { matrix } = form::texture(1.0, 0.0, [0.25, -0.5]) else {
        panic!("slide must change only the UV transform");
    };
    assert_eq!(matrix, [[1.0, 0.0, 0.25], [0.0, 1.0, -0.5]]);
}

/// The name of the area that is edited stands in the picture's corner: what
/// else is said there goes under it. With no graphics card the World has no
/// picture, so what is drawn over one is drawn here.
#[test]
fn the_name_of_an_open_area_keeps_its_corner() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("geometry-hand-corner");
    let mut app = level(&t);
    let target = app.bsp_groups()[0].clusters[0].target;
    let mut h = window(&mut app, WorldTool::Select);
    let mut view = ViewportView::new();
    let mut foot = |h: &mut Headless, app: &App| {
        h.draw(|ui| {
            ui.window("the picture").position([0.0; 2], Condition::Always).size([640.0, 480.0], Condition::Always).build(|| {
                view.mesh_overlay(ui, &app.desk(), GizmoSurface::Viewport, app.session.camera(), [0.0, 20.0], [640.0, 440.0], false);
            });
        })
        .unwrap();
        view.mesh_label_foot()
    };
    assert_eq!(foot(&mut h, &app), 0.0, "nothing is edited");
    app.dispatch(Action::Model(crate::app::modeling::ModelAction::Open(target)));
    // It is read on a thread of its own.
    for _ in 0..1_000 {
        if app.modeling.session.active.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        h.frame(&mut app, 1.0 / 60.0).unwrap();
    }
    assert!(foot(&mut h, &app) > 0.0, "{:?}", app.modeling.session.active);
}
