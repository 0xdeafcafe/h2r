//! A control that is off says why (docs/apps/studio/design-standards.md,
//! "Control states"): the pointer over Forge and Lightmaps in the bar's
//! Maps menu with no scenario open, and over the World toolbar's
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

    // Maps > Forge and Lightmaps need a scenario: one menu, each hovered.
    h.step(&mut app, &Step::Click("##studio-bar>###bar-menu-maps".into(), Button::Left)).unwrap();
    for (id, name) in [("forge", "off-maps-forge"), ("lightmaps", "off-maps-lightmaps")] {
        let why = crate::app::commands::catalogue::off(&app, crate::app::commands::catalogue::find(id).unwrap());
        assert_eq!(why.as_deref(), Some("Open a scenario first"), "{id}");
        h.step(&mut app, &Step::Hover(format!("###bar-{id}"))).unwrap();
        h.screenshot(&mut app, 4, &dir.join(format!("{name}.png"))).unwrap();
        assert!(tooltips(&h) > 0, "{name}: the off row shows no tooltip");
    }
    // Assets' Fonts and Captures are on: no reason
    // borrowed from the off rows of Maps (the pointer over the sibling
    // opens it, `controls::menu_bar`).
    h.step(&mut app, &Step::Move("##studio-bar>###bar-menu-assets".into())).unwrap();
    h.frames(&mut app, 2).unwrap();
    for id in ["fonts", "films"] {
        h.step(&mut app, &Step::Hover(format!("###bar-{id}"))).unwrap();
        h.frames(&mut app, 4).unwrap();
        assert_eq!(tooltips(&h), 0, "{id}: an on row shows the off row's reason");
    }
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();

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
/// Reopen closed tab ⇧⌘T), an Outliner row's, the bar's Go menu and the
/// World toolbar's More.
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

    // The bar's Go menu: its rows carry the tab keys.
    if h.scene.find("##studio-bar>###bar-go").is_ok() {
        h.step(&mut app, &Step::Click("##studio-bar>###bar-go".into(), Button::Left)).unwrap();
        h.screenshot(&mut app, 4, &dir.join("menu-bar-go.png")).unwrap();
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
    }

    // The World toolbar's More.
    if h.scene.find("###toolbar-more").is_ok() {
        h.step(&mut app, &Step::Click("###toolbar-more".into(), Button::Left)).unwrap();
        h.screenshot(&mut app, 4, &dir.join("menu-toolbar-more.png")).unwrap();
    }
    drop(turn);
}

/// The bar's three ribbons (Maps, Modes, Assets) and the menu bar's Game
/// and File menus, each open over an open scenario, at the two window
/// sizes the owner checks: `menus-<menu>-<w>x<h>.png` in
/// `<temp>/studio-frame-shots/` (docs/apps/studio/frame.md, "Menus").
#[test]
fn the_ribbons_and_the_game_and_file_menus_open() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    for size in [[1440.0, 900.0], [1100.0, 760.0]] {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let t = crate::play::testing::Temp::new("ribbon-shots");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(t.map("example")));
        let _world = super::tests::world_picture(&mut h, &mut app, "ribbon-shots");
        h.frames(&mut app, 3).unwrap();
        let name = |menu: &str| dir.join(format!("menus-{menu}-{}x{}.png", size[0], size[1]));
        // One click opens Maps; the pointer over a sibling opens that one
        // (`controls::menu_bar`), as a player moves along the bar.
        h.step(&mut app, &Step::Click("##studio-bar>###bar-menu-maps".into(), Button::Left)).unwrap();
        for (menu, row) in [("maps", "###bar-new-map"), ("modes", "###bar-skulls"), ("assets", "###bar-tags")] {
            h.step(&mut app, &Step::Move(format!("##studio-bar>###bar-menu-{menu}"))).unwrap();
            h.frames(&mut app, 2).unwrap();
            assert!(h.scene.items.iter().any(|i| i.label.ends_with(row)), "{menu}: the ribbon is not open");
            h.screenshot(&mut app, 4, &name(menu)).unwrap();
        }
        // Escape twice, then frames, as before the click that opened File
        // in the first version: the ribbon and any nav highlight both go.
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 2)).unwrap();
        h.frames(&mut app, 4).unwrap();
        // The menu bar is drawn in the window here (`Studio::window_menu_bar`).
        // File opens on a click; the pointer over Game then opens Game, as
        // in a menu bar (a click on Game straight after the ribbon's Escape
        // only lit its title). Each menu's rows are drawn before its shot:
        // a row's id ends `###<its title>` (`window_rows`), in Dear ImGui's
        // `##Menu_` windows. A row is an invisible button, which reports no
        // label: the probe is told the ids to look for (`probe::want`).
        let file_rows = ["Save", "Games", "Imports..."];
        let game_rows = ["Play", "Pending edits", "Session", "Rendering", "Objects", "VR"];
        crate::probe::want(file_rows.iter().chain(&game_rows).map(|r| format!("###{r}")).collect());
        // What the scene holds of the menus, for a failure's message.
        let dump = |h: &Headless| {
            let items = h.scene.items.iter().filter(|i| i.window.contains("Menu") || i.label.contains("Save"));
            format!("menu items: {:?}", items.map(|i| (i.window.as_str(), i.label.as_str())).collect::<Vec<_>>())
        };
        let drawn = |h: &Headless, rows: &[&str]| {
            assert!(h.scene.windows.iter().any(|w| w.name.contains("##Menu_")), "no menu open; {}", dump(h));
            for row in rows {
                let id = format!("###{row}");
                assert!(
                    h.scene.items.iter().any(|i| i.window.contains("##Menu_") && i.label.ends_with(&id)),
                    "{row}: not drawn; {}",
                    dump(h)
                );
            }
        };
        // The pointer rests on File for a few frames before the click. While
        // a popup still holds the focus, Dear ImGui lets no other window's
        // item take a press: the click only closes that popup (the first
        // version's Game shot lit the title and opened nothing, and the
        // click after it opened File). So a click that opens no menu is
        // followed by one more, and the menu must be open after it.
        h.step(&mut app, &Step::Move("##MainMenuBar>File".into())).unwrap();
        h.frames(&mut app, 3).unwrap();
        h.step(&mut app, &Step::Click("##MainMenuBar>File".into(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        if !h.scene.windows.iter().any(|w| w.name.contains("##Menu_")) {
            eprintln!("the first click on File opened no menu; {}", dump(&h));
            h.step(&mut app, &Step::Click("##MainMenuBar>File".into(), Button::Left)).unwrap();
            h.frames(&mut app, 3).unwrap();
        }
        drawn(&h, &file_rows);
        h.screenshot(&mut app, 4, &name("file")).unwrap();
        h.step(&mut app, &Step::Move("##MainMenuBar>Game".into())).unwrap();
        h.frames(&mut app, 2).unwrap();
        // Inspect is a section of Game between rules, not a submenu.
        drawn(&h, &game_rows);
        assert!(!h.scene.items.iter().any(|i| i.window.contains("##Menu_") && i.label.ends_with("###Games")), "File stayed open");
        h.screenshot(&mut app, 4, &name("game")).unwrap();
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 2)).unwrap();
        h.frames(&mut app, 2).unwrap();
        crate::probe::want(Vec::new());
    }
    drop(turn);
}
