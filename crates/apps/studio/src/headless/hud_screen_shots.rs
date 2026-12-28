//! The HUD and menu screen (docs/apps/studio/design/hud-ui.md) as pictures:
//! a HUD of the invented map with a piece picked and moved, the drawing
//! without the edits, the split screen's shape, every shape at once, the page
//! with no HUD on it, its list of maps and a map of its own, a package's HUD,
//! a piece added to one and a screen of ours. One PNG each in `<temp>/studio-frame-shots/` (`hud-screen-*.png`).
use super::*;
use crate::app::frame::{Link, Scope};
use crate::app::graph::Address;
use crate::app::package_hud::PackageHudAction;
use crate::app::pieces::Show;
use crate::app::menus::View;
use crate::app::pieces::Front;
use crate::app::{Action, App, Doc};
use crate::script::{Button, Step};
use dear_imgui_rs::Key;
use hud_edit::{WidgetKey, WidgetKind};

const PANEL: WidgetKey = WidgetKey { kind: WidgetKind::Bitmap, index: 0 };

fn shot(h: &mut Headless, app: &mut App, name: &str) {
    let dir = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&dir);
    h.screenshot(app, 4, &dir.join(format!("hud-screen-{name}.png"))).unwrap();
}

fn hop(h: &mut Headless, app: &mut App, address: Address) {
    app.frame.world_beside = Some(false);
    app.frame.chain.restore(None);
    app.frame.chain.hop(Link { address, lens: "primary".into(), selection: None, scope: Scope::Everywhere });
    h.frames(app, 6).unwrap();
}

#[test]
fn a_hud_opens_on_its_picture_and_a_piece_is_picked_and_nudged() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("h2studio-hud-screen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let map = dir.join("hudtest.map");
    std::fs::write(&map, hud_edit::fixture::build().0).unwrap();
    let mut app = App::new();
    app.set_data_root(dir.join("data"));
    app.dispatch(Action::OpenSource(map));
    app.inline(|app| app.dispatch(Action::BrowseTags(Some("hudtest".into()))));
    h.frames(&mut app, 2).unwrap();
    let id = crate::app::tag_api::find_tag(app.shown_tags(), r"nhdt:invented\hud\player").expect("the map has it");
    let address = app.tag_address(id).unwrap();
    hop(&mut h, &mut app, address);
    assert_eq!(app.menus_view(), View::Design, "a HUD opens in Design");
    assert_eq!(app.hud.why, None);
    shot(&mut h, &mut app, "open");

    h.step(&mut app, &Step::Click("hud-piece-bitmap:0".into(), Button::Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.hud.selected, Some(PANEL), "a press in the list picks it");
    let (x, y) = app.hud.offset(PANEL).unwrap();
    let front = app.flat_front().expect("the HUD is in front");
    let pieces = app.pieces(&front).expect("it is drawn");
    let piece = pieces.iter().find(|p| p.id == "bitmap:0").unwrap();
    let [left, top, right, bottom] = piece.at;
    let put = app.piece_put(&front, piece, [left + 2.0, top, right + 2.0, bottom], None, false);
    app.dispatch(put.expect("it moves"));
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.hud.offset(PANEL), Some((x + 2, y)));
    shot(&mut h, &mut app, "picked");

    app.board.show = Show::Before;
    shot(&mut h, &mut app, "before");
    app.board.show = Show::Now;
    h.step(&mut app, &Step::Key(Key::Key2, 1)).unwrap();
    h.frames(&mut app, 3).unwrap();
    shot(&mut h, &mut app, "half");

    // Every shape at once: a press takes the piece in the shape it is in.
    h.step(&mut app, &Step::Key(Key::A, 1)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(app.shapes_shown());
    let sheet = app.flat_shapes(&front).expect("it is drawn");
    let wide = sheet.cell(2, hud_edit::Mode::Full).unwrap();
    h.step(&mut app, &Step::Click(format!("hud-shapes-{wide}-bitmap:1"), Button::Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.hud.selected, Some(WidgetKey { kind: WidgetKind::Bitmap, index: 1 }));
    assert_eq!(app.hud.state.mode, hud_edit::Mode::Full, "the shape it was pressed in");
    shot(&mut h, &mut app, "shapes");
    app.shapes.centred = true;
    shot(&mut h, &mut app, "shapes-centred");
    // The tag stays in the history. The reply and the picture must both
    // belong to the newly requested menu, even with a HUD open in Design.
    let reply = crate::api::Api::new().call(&mut app, "menus.set",
        serde_json::json!({"view":"screens", "screen":"ours:mods", "all_sizes":false})).unwrap();
    h.frames(&mut app, 4).unwrap();
    assert_eq!(reply["screen"], "ours:mods");
    assert_eq!(app.menus_view(), View::Screens);
    assert_eq!(app.menus_picked(), Some(Front::Ours("mods".into())));
    assert!(app.ui_screens.shot().is_some());
    assert!(h.scene.find("pane-menus-screens>###menus-pick-mods").is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The page with no HUD on it, the list of the maps, and the HUD of a map
/// that is opened for the page alone: it is dragged, undone and saved to
/// another file, all by its own controls.
#[test]
fn a_map_of_the_pages_own_is_picked_changed_and_saved() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("h2studio-hud-own-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let map = dir.join("hudtest.map");
    std::fs::write(&map, hud_edit::fixture::build().0).unwrap();
    let mut app = App::new();
    app.set_data_root(dir.join("data"));
    app.dispatch(Action::OpenSource(map));
    // It is no level, so its tags are looked in. With them put away the page
    // lists the HUDs of the disc's map, and the maps stand folded under them.
    app.inline(|app| app.dispatch(Action::BrowseTags(None)));
    app.dispatch(Action::OpenPage("hud".into()));
    h.frames(&mut app, 4).unwrap();
    assert_eq!(app.visible_doc(), Some(Doc::Hud));
    assert!(h.scene.find("win:###screen-menus").is_ok(), "the page has the HUDs to open");
    shot(&mut h, &mut app, "none");

    let click = |id: &str| Step::Click(id.into(), Button::Left);
    shot(&mut h, &mut app, "maps");
    // A search opens every group there is.
    h.step(&mut app, &click("pane-menus-screens>##menus-find")).unwrap();
    h.step(&mut app, &Step::Type("hudtest".into())).unwrap();
    h.frames(&mut app, 2).unwrap();
    h.step(&mut app, &click("###huds-map-hudtest")).unwrap();
    h.frames(&mut app, 4).unwrap();
    assert!(app.hud.own().is_some(), "the map is the page's own");
    assert!(app.hud_page());
    let front = app.flat_front().expect("its HUD is in front");
    assert!(front.is_hud());

    let stray = WidgetKey { kind: WidgetKind::Bitmap, index: 2 };
    let (_, middle) = h.scene.find("###hud-bitmap:2").unwrap();
    let from = app.hud.offset(stray).unwrap();
    // On whole points: Dear ImGui floors the pointer to them.
    let [x, y] = middle.map(f32::floor);
    let at = |by: f32| format!("{},{}", x + by, y);
    for step in [Step::Move(at(0.0)), Step::Down, Step::Move(at(30.0)), Step::Move(at(60.0)), Step::Up] {
        h.step(&mut app, &step).unwrap();
    }
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.hud.selected, Some(stray));
    assert!(app.hud.offset(stray).unwrap().0 > from.0, "it went to the right");
    assert_eq!(app.hud.own().unwrap().history().count(), 1, "a drag is one step");
    assert!(app.tool_dirty(crate::app::ToolKind::Hud));
    shot(&mut h, &mut app, "own");

    app.dispatch(Action::Undo);
    assert_eq!(app.hud.offset(stray), Some(from));
    app.dispatch(Action::Redo);
    let saved = dir.join("saved.map");
    app.dispatch(Action::HudSaveAs(saved.clone()));
    assert!(saved.is_file() && !app.tool_dirty(crate::app::ToolKind::Hud));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_packages_hud_opens_on_the_same_screen() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("h2studio-package-hud-shot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let huds = dir.join("content/ui/huds");
    std::fs::create_dir_all(&huds).unwrap();
    std::fs::write(dir.join("content/ui/package.toml"), include_str!("../../../../../content/ui/package.toml")).unwrap();
    let text = include_str!("../../../../../content/superbounce/huds/superbounce.hud.yaml");
    std::fs::write(huds.join("superbounce.hud.yaml"), text).unwrap();
    let mut app = App::new();
    app.ui_screens.edit.ours.set_checkout(Some(dir.clone()));
    h.frames(&mut app, 2).unwrap();
    hop(&mut h, &mut app, Address::Other { kind: "hud".into(), rest: "ui/superbounce".into() });
    assert_eq!(app.menus_view(), View::Design, "a package's HUD opens in Design");
    let front = app.flat_front().expect("it is in front");
    // Its first state has only what the game places: the bar shows once a
    // charge is held.
    app.dispatch(Action::PackageHud("superbounce".into(), PackageHudAction::State("held".into())));
    let pieces = app.pieces(&front).unwrap_or_else(|| panic!("{:?}", app.package_why()));
    let picked = pieces.iter().find(|p| p.drawn && p.stays.is_none()).expect("one of them moves").id.clone();
    app.dispatch(App::piece_pick(&front, Some(&picked)));
    h.frames(&mut app, 3).unwrap();
    shot(&mut h, &mut app, "package");
    app.shapes_flip();
    shot(&mut h, &mut app, "package-shapes");
    app.shapes_flip();
    let file = || std::fs::read_to_string(huds.join("superbounce.hud.yaml")).unwrap();
    assert_eq!(file(), text, "looking at it writes nothing");

    // Its pieces are a list: a press picks one, and its tools work on it.
    let click = |id: &str| Step::Click(id.into(), Button::Left);
    h.step(&mut app, &click("###hud-list-1")).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.piece_picked(&front).as_deref(), Some(pieces[1].id.as_str()));
    h.step(&mut app, &click("##hud-list-tool-5")).unwrap();
    h.frames(&mut app, 3).unwrap();
    let copy = format!("{}-2", pieces[1].id);
    assert_eq!(app.piece_picked(&front).as_deref(), Some(copy.as_str()), "the copy is made and picked");
    h.step(&mut app, &click("##hud-list-tool-0")).unwrap();
    h.frames(&mut app, 3).unwrap();
    shot(&mut h, &mut app, "package-add");
    h.step(&mut app, &click("###menu-hud-add-text")).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(app.piece_picked(&front).is_some_and(|id| id.ends_with(".text")), "{:?}", app.piece_picked(&front));
    shot(&mut h, &mut app, "package-list");
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(file(), text, "two steps, and the text is as it was");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_screen_of_ours_opens_on_its_picture() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let mut app = App::new();
    app.ui_screens.edit.ours.set_checkout(None);
    h.frames(&mut app, 2).unwrap();
    hop(&mut h, &mut app, Address::Other { kind: "screen".into(), rest: "ui/kit.example".into() });
    assert_eq!(app.menus_view(), View::Design, "a screen of ours opens in Design");
    app.dispatch(Action::UiEdit(crate::app::ui_screens::edit::EditAction::Select(Some("title".into()))));
    h.frames(&mut app, 3).unwrap();
    shot(&mut h, &mut app, "ours");
    h.step(&mut app, &Step::Key(Key::A, 1)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(app.shapes_shown());
    shot(&mut h, &mut app, "ours-shapes");

    // And back to all of them.
    h.step(&mut app, &Step::Click("##menus-view-1".into(), Button::Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.flat_front(), None, "no one screen is in front");
    assert_eq!(app.menus_picked(), Some(Front::Ours("kit.example".into())), "it stays picked");
}
