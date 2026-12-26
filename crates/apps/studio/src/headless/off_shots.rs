//! A control that is off says why (docs/apps/studio/design-standards.md,
//! "Control states"): the pointer over Forge and Lightmaps in the Level
//! menu with no scenario open, and over the World toolbar's
//! Delete with nothing selected, shows the reason as a tooltip while the
//! control stays greyed. One PNG each in `<temp>/studio-frame-shots/`.
use super::*;
use super::frame_shots::out_dir;
use crate::app::{Action, App};

/// The tooltip windows drawn last frame.
fn tooltips(h: &Headless) -> usize {
    h.scene.windows.iter().filter(|w| w.name.starts_with("##Tooltip")).count()
}

#[test]
fn an_off_menu_row_and_tool_show_why_on_hover() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::play::testing::Temp::new("off-shots");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    h.frames(&mut app, 3).unwrap();

    // Level > Forge and Lightmaps need a scenario: one menu, each hovered.
    h.step(&mut app, &Step::Click("##menu-row>###menus-head-3".into(), Button::Left)).unwrap();
    for (id, name) in [("forge", "off-level-forge"), ("lightmaps", "off-level-lightmaps")] {
        let why = crate::app::commands::catalogue::off(&app, crate::app::commands::catalogue::find(id).unwrap());
        assert_eq!(why.as_deref(), Some("Open a scenario first"), "{id}");
        h.step(&mut app, &Step::Hover(format!("###menu-{id}"))).unwrap();
        h.screenshot(&mut app, 4, &dir.join(format!("{name}.png"))).unwrap();
        assert!(tooltips(&h) > 0, "{name}: the off row shows no tooltip");
    }
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 2)).unwrap();

    // The World toolbar's More > Delete with nothing selected.
    app.dispatch(Action::OpenSource(t.map("example")));
    let _world = super::tests::world_picture(&mut h, &mut app, "off-shots");
    app.dispatch(Action::Select(None));
    h.frames(&mut app, 3).unwrap();
    h.step(&mut app, &Step::Click("###toolbar-more".into(), Button::Left)).unwrap();
    // More lists every group (~840 pt of rich rows), so on a 900 pt window
    // Delete sits below the fold until the popup scrolls to it.
    h.step(&mut app, &Step::Move("###more-volume".into())).unwrap();
    h.step(&mut app, &Step::Wheel(-4.0)).unwrap();
    h.step(&mut app, &Step::Hover("###more-delete".into())).unwrap();
    h.screenshot(&mut app, 4, &dir.join("off-toolbar-delete.png")).unwrap();
    assert!(tooltips(&h) > 0, "the off Delete tool shows no tooltip");
    drop(turn);
}

/// The menus draw the shared row with their keys and open beside what
/// opened them: a document tab's menu (Close ⌘W, Close others ⌥⌘W,
/// Reopen closed tab ⇧⌘T), an Outliner row's and the World toolbar's More.
#[test]
fn the_menus_draw_the_shared_rows_beside_their_item() {
    use crate::app::level_tab::LevelTab;
    use crate::app::frame::Scope;
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::play::testing::Temp::new("menu-shots");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(t.map("example")));
    let _world = super::tests::world_picture(&mut h, &mut app, "menu-shots");
    let menu_below = |h: &Headless, what: &str, item: [f32; 4]| {
        let popup = h.scene.windows.iter().rev().find(|w| w.name.starts_with("##Popup") || w.name.contains("-context"));
        let popup = popup.unwrap_or_else(|| panic!("{what}: no menu open"));
        assert!(popup.rect[1] >= item[3] - 0.5 || popup.rect[3] <= item[1] + 0.5, "{what}: the menu covers its item");
    };

    // A tag tab's menu.
    app.frame.chain.hop(crate::app::frame::Link {
        address: crate::app::graph::Address::tag(&tags::repo::TagKey::new(map::FourCC(*b"weap"), "objects\\test\\blaster")),
        lens: "data".into(),
        selection: None,
        scope: Scope::Level("example".into()),
    });
    h.frames(&mut app, 4).unwrap();
    let (tab, _) = h.scene.find("##document-tabs>###document-Tag").unwrap();
    h.step(&mut app, &Step::Click("##document-tabs>###document-Tag".into(), Button::Right)).unwrap();
    h.screenshot(&mut app, 4, &dir.join("menu-tab.png")).unwrap();
    menu_below(&h, "the tab menu", tab);
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();

    // An Outliner row's menu.
    app.dispatch(Action::OpenPage("world".into()));
    app.choose_level_tab(LevelTab::Outliner);
    h.frames(&mut app, 4).unwrap();
    let (row, _) = h.scene.find("Scenery-0").unwrap();
    h.step(&mut app, &Step::Click("Scenery-0".into(), Button::Right)).unwrap();
    h.screenshot(&mut app, 4, &dir.join("menu-outliner-row.png")).unwrap();
    menu_below(&h, "the row menu", row);
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();

    // The World toolbar's More.
    if h.scene.find("###toolbar-more").is_ok() {
        h.step(&mut app, &Step::Click("###toolbar-more".into(), Button::Left)).unwrap();
        h.screenshot(&mut app, 4, &dir.join("menu-toolbar-more.png")).unwrap();
    }
    drop(turn);
}

/// Every menu of the menu row, open over an open scenario, at the two
/// window sizes the owner checks: `menus-<menu>-<w>x<h>.png` in
/// `<temp>/studio-frame-shots/` (docs/apps/studio/frame.md, "Menus").
#[test]
fn the_menus_open_over_a_level() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    for size in [[1440.0, 900.0], [1100.0, 760.0]] {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let t = crate::play::testing::Temp::new("menu-row-shots");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(t.map("example")));
        let _world = super::tests::world_picture(&mut h, &mut app, "menu-row-shots");
        h.frames(&mut app, 3).unwrap();
        let shown = |h: &Headless, id: &str| h.scene.items.iter().any(|i| i.label.ends_with(&format!("###menu-{id}")));
        // One click opens File; the pointer over a title opens its menu
        // after that, as in a menu bar.
        h.step(&mut app, &Step::Click("##menu-row>###menus-head-0".into(), Button::Left)).unwrap();
        for (n, menu) in crate::ui::native_menu::menu_titles().iter().enumerate() {
            let row = match menu.as_str() {
                "file" => "save",
                "edit" => "undo",
                "view" => "back",
                "level" => "maps",
                "tag" => "tags",
                "game" => "game-audio",
                "animate" => "films",
                "tools" => "device-builds",
                "window" => "next-tab",
                "help" => "cheat-sheet",
                menu => panic!("{menu}: no row to look for"),
            };
            h.step(&mut app, &Step::Move(format!("##menu-row>###menus-head-{n}"))).unwrap();
            h.frames(&mut app, 2).unwrap();
            assert!(shown(&h, row), "{menu}: not open");
            assert_eq!(shown(&h, "save"), menu == "file", "{menu}: File stayed open");
            h.screenshot(&mut app, 4, &dir.join(format!("menus-{menu}-{}x{}.png", size[0], size[1]))).unwrap();
        }
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 2)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert!(!shown(&h, "cheat-sheet"), "Escape puts the menu away");
    }
    drop(turn);
}
