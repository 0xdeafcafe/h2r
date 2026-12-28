use super::*;
use crate::app::commands::catalogue::Menu;
use crate::app::commands::menu_bar::WindowItem;
use crate::app::graph::tests::Temp;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};

fn page(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(tmp.path("data"));
    app.open_page("make").unwrap();
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    h.frames(&mut app, 4).unwrap();
    test(&mut h, &mut app);
}

fn click(h: &mut Headless, app: &mut App, id: &str) {
    h.step(app, &Step::Click(id.into(), Button::Left)).unwrap_or_else(|why| panic!("{id}: {why}"));
}

#[test]
fn the_kind_search_matches_words_in_the_inputs_and_the_routes_are_file_commands() {
    let ids = |query| matching(query).into_iter().map(|kind| kind.id).collect::<Vec<_>>();
    assert_eq!(ids(""), ["picture", "sound", "voice", "model", "level", "tag", "game-type"]);
    assert_eq!(ids("  WAV  tracks "), ["sound"]);
    assert_eq!(ids("16-bit PCM"), ["sound"]);
    assert_eq!(ids("PNG references"), ["picture"]);
    assert_eq!(ids("file"), ["picture"]);
    assert_eq!(ids("prepared text"), ["voice"]);
    assert_eq!(ids("rules script"), ["game-type"]);
    assert_eq!(ids("model.YAML atlas"), ["model"]);
    assert!(ids("unmatched").is_empty());

    for kind in &KINDS {
        for &route in kind.routes {
            if let File(id) = route {
                let command = catalogue::get(id);
                assert!(command.menu == Menu::File && command.group == "New", "{id}");
            }
        }
    }
}

#[test]
fn choosing_level_only_reveals_its_commands_and_disabled_mesh_import_does_nothing() {
    page("maker-routes-level", |h, app| {
        for kind in &KINDS {
            assert!(h.scene.find(&format!("###maker-kind-{}", kind.id)).is_ok(), "{}", kind.name);
        }
        click(h, app, "###maker-kind-level");
        assert!(app.dialogs.new_map.is_none());
        assert!(app.window_menus.queued.is_empty());
        assert!(h.scene.find("###maker-route-new-map").is_ok());
        assert!(h.scene.find("###maker-route-import-mesh").is_ok());

        let mesh = catalogue::get("import-mesh");
        assert_eq!(catalogue::off(app, mesh).as_deref(), app.window_menus.reason(WindowItem::ImportMesh));
        assert!(catalogue::off(app, mesh).is_some());
        click(h, app, "###maker-route-import-mesh");
        assert!(app.window_menus.queued.is_empty() && app.dialogs.new_map.is_none());

        click(h, app, "###maker-route-new-map");
        assert!(app.dialogs.new_map.is_some());
    });
}

#[test]
fn arrows_and_return_choose_a_kind_then_its_route_opens_the_existing_starter_form() {
    page("maker-routes-search", |h, app| {
        click(h, app, "##maker-kind-search");
        h.step(app, &Step::Type("name".into())).unwrap();
        assert!(h.scene.find("###maker-kind-level").is_ok());
        assert!(h.scene.find("###maker-kind-game-type").is_ok());
        assert!(h.scene.find("###maker-kind-picture").is_err());

        h.step(app, &Step::Key(Key::DownArrow, 1)).unwrap();
        assert!(h.scene.find("###maker-route-game-type").is_err());
        let before = app.rules.text.clone();
        h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
        h.frames(app, 3).unwrap();
        assert!(h.scene.find("###maker-route-game-type").is_ok());
        assert!(h.scene.find("###rules-new-blank").is_err());
        assert_eq!(app.rules.text, before);

        click(h, app, "###maker-route-game-type");
        assert!(h.scene.find("###rules-new-blank").is_ok());
        assert_eq!(app.rules.text, before);
    });
}

#[test]
fn recent_keeps_open_documents_once_and_still_opens_them_during_a_search() {
    page("maker-routes-recent", |h, app| {
        for key in ["rules", "skulls", "rules", "make"] {
            app.open_page(key).unwrap();
            h.frames(app, 2).unwrap();
        }
        let docs = recent_docs(app).collect::<Vec<_>>();
        assert_eq!(&docs[..2], &[Doc::Rules, Doc::Skulls]);
        assert_eq!(docs.iter().filter(|&&doc| doc == Doc::Rules).count(), 1);
        click(h, app, "##maker-kind-search");
        h.step(app, &Step::Type("not a kind".into())).unwrap();
        assert!(h.scene.find("###maker-kind-sound").is_err());
        assert!(h.scene.find("###maker-recent-Rules").is_ok());
        click(h, app, "###maker-recent-Skulls");
        assert_eq!(app.front_doc(), Some(Doc::Skulls));
    });
}

#[test]
fn the_sound_code_command_opens_the_shared_code_form() {
    page("maker-routes-code", |h, app| {
        click(h, app, "###maker-kind-sound");
        assert_eq!(app.maker.ui.route, MakerRoute::Other);
        assert!(h.scene.find("###maker-route-new-sound").is_ok());
        assert!(h.scene.find("###maker-route-new-sound-file").is_ok());
        click(h, app, "###maker-route-new-code");
        assert_eq!(app.maker.ui.route, MakerRoute::Code);
        assert_eq!(app.maker.ui.makes, crate::app::new_asset::Made::Sound);
        assert!(h.scene.find("##maker-script").is_ok());
        assert!(app.maker.runs.is_empty());
    });
}
