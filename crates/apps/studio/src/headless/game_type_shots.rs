//! Game content and the game type screen (each of its lenses, the
//! Presets lens's form and its long-choice picker open, Firefight's Map
//! setup), Skulls and Campaigns (fresh and in use, Add mission's picker
//! open; docs/apps/studio/game-setup.md),
//! drawn headless over the repo's built-in scripts and a temporary data
//! root whose package holds game types of its own: one with presets, one
//! under a long name, one that does not build. One PNG each in
//! `<temp>/studio-game-type-shots/`, at
//! 1440 x 900, 1100 x 760 and 900 x 700, each checked with the gate's
//! geometry, text and control checks scoped to the page's window.
use serde_json::json;
use studio_proto::method as m;

use super::*;
use crate::api::Api;
use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_content::Origin;
use crate::app::game_setup::game_type::Lens;
use crate::app::game_setup::presets::PresetEdit;
use crate::app::game_setup::skulls::SkullsEdit;
use crate::app::{Action, App};

const SIZES: [[f32; 2]; 3] = [[1440.0, 900.0], [1100.0, 760.0], [900.0, 700.0]];

/// Where the shots are written.
fn out_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("studio-game-type-shots")
}

/// A long name, past the Name column at either size.
const LONG: &str = "A game type with a name long enough to be cut in its column";

/// Saves `source` to package `rules-example` as a rules item; answers the
/// file.
fn save(api: &mut Api, app: &mut App, source: &str) -> std::path::PathBuf {
    api.call(app, m::RULES_OPEN, json!({"source": source})).unwrap();
    let saved = api.call(app, m::GAME_TYPE_SAVE, json!({"lens": "rules", "package": "rules-example"})).unwrap();
    std::path::PathBuf::from(saved["path"].as_str().unwrap())
}

/// An app over `root` whose package holds three game types: Team Rush with
/// three presets, one under a long name, and one that does not build.
fn with_package(root: &std::path::Path) -> App {
    let mut app = App::new();
    app.set_data_root(root.to_path_buf());
    let mut api = Api::new();
    api.call(&mut app, m::PACKAGE_NEW, json!({"id": "rules-example", "name": "Rules example"})).unwrap();
    save(
        &mut api,
        &mut app,
        "rules \"Team Rush\" 1\ntype slayer\nuses slayer\nabout \"Teams race to the score.\"\n\npreset \"Rush\" {\n    about \"First to twenty.\"\n    score_limit = 20\n}\n\npreset \"Long rush\" {\n    score_limit = 50\n    starting_weapon = magnum\n    shields = overshields\n    motion_sensor = false\n    light_vehicle = ghost\n}\n\npreset \"Practice\" {\n}\n",
    );
    save(&mut api, &mut app, &format!("rules \"{LONG}\" 1\ntype slayer\nuses slayer\n"));
    let broken = save(&mut api, &mut app, "rules \"Broken rush\" 1\ntype slayer\nuses slayer\n");
    // The error at the end of a line longer than the error view is wide:
    // the well scrolls sideways to keep its caret in sight.
    let long = format!("    score(p, {}1 ]", "1 + ".repeat(64));
    std::fs::write(&broken, format!("rules \"Broken rush\" 1\ntype slayer\nuses slayer\n\non score(p) {{\n{long}\n}}\n")).unwrap();
    app.dispatch(Action::GameSetup(SetupAction::ContentRefresh));
    app
}

/// Draw `app`, write `name`'s PNG, and fail on any finding in a window
/// whose name holds `window`.
fn shot(h: &mut Headless, app: &mut App, name: &str, window: &str, mouse: Option<[f32; 2]>) -> std::path::PathBuf {
    let size = h.size;
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Some(at) = mouse {
        h.mouse(at, false);
    }
    let path = dir.join(format!("{name}-{}x{}.png", size[0], size[1]));
    h.screenshot(app, 6, &path).unwrap();
    let mine = |w: &str| w.contains(window);
    let (items, windows) = (h.scene.items.clone(), h.scene.windows.clone());
    let mut found: Vec<String> = crate::ui::kit::audit::check(&items, &h.controls).into_iter().filter(|f| mine(f.as_str())).collect();
    found.extend(crate::ui::kit::audit::check_id_conflicts(&std::mem::take(&mut h.id_conflicts)));
    let widths = super::gate::text_widths(h, items.iter());
    found.extend(
        crate::layout_check::check(&items, &windows, size)
            .into_iter()
            .chain(crate::layout_check::check_items(&items, &windows))
            .chain(crate::layout_check::check_text(&items, |t| widths.get(t).copied()))
            .filter(|f| mine(f.window.as_str()))
            .map(|f| f.line())
            // The long name is cut on purpose: pointing at the card says it whole.
            .filter(|f| !(f.starts_with("text-cut") && f.contains(LONG))),
    );
    assert!(found.is_empty(), "{name} at {size:?}: {found:#?}");
    path
}

/// The rectangle of the item whose label holds `what`, drawn last frame.
fn item_at(h: &Headless, what: &str) -> Option<[f32; 4]> {
    h.scene.items.iter().find(|i| i.label.contains(what)).map(|i| i.rect)
}

/// Click the item whose label holds `what`, and let the click land.
fn click(h: &mut Headless, app: &mut App, what: &str) {
    h.frames(app, 2).unwrap();
    let r = item_at(h, what).unwrap_or_else(|| panic!("{what} is drawn"));
    let at = [(r[0] + r[2]) * 0.5, (r[1] + r[3]) * 0.5];
    h.mouse(at, true);
    h.frames(app, 1).unwrap();
    h.mouse(at, false);
    h.frames(app, 2).unwrap();
    h.mouse([-1.0e4, -1.0e4], false);
}

/// Presses "Only what it changes" on the Presets lens's bar, or behind the
/// arrow that has what a narrow bar has no room for, which is then closed.
fn only_what_it_changes(h: &mut Headless, app: &mut App) {
    const TOOL: &str = "##preset-changed";
    h.frames(app, 2).unwrap();
    if item_at(h, TOOL).is_some() {
        return click(h, app, TOOL);
    }
    click(h, app, "##rules-more");
    click(h, app, TOOL);
    h.step(app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
}

#[test]
fn game_content_and_the_presets_lens_draw_on_real_data() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("game-type-shots");
    let mut written = Vec::new();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        // Game content: the built-ins, the examples and the package's,
        // Team Rush selected and another row under the mouse, each showing
        // its commands.
        let mut app = with_package(&t.0.join(format!("data-{}", size[0])));
        app.open_page("game-content").unwrap();
        let rush = app.game_content_rows().into_iter().find(|r| r.title == "Team Rush").expect("Team Rush is listed").id;
        app.game_setup.content_selected = Some(rush);
        h.frames(&mut app, 3).unwrap();
        let row = item_at(&h, "content-row-").expect("a row is drawn");
        written.push(shot(&mut h, &mut app, "content", "game-content", Some([row[0] + 40.0, (row[1] + row[3]) * 0.5])));
        h.mouse([-1.0e4, -1.0e4], false);
        // The packages' rows alone: Team Rush, the long name, the broken one.
        app.dispatch(Action::GameSetup(SetupAction::ContentOrigin(Some(Origin::Package))));
        written.push(shot(&mut h, &mut app, "content-packages", "game-content", None));
        app.game_setup.content_query = "no such game type".into();
        written.push(shot(&mut h, &mut app, "content-no-match", "game-content", None));
        // A search that finds built-in rows only, under Packages: Search all.
        app.game_setup.content_query = "slayer".into();
        written.push(shot(&mut h, &mut app, "content-no-match-filter", "game-content", None));
        app.game_setup.content_query.clear();
        // A data root with no package: Packages has none.
        let mut bare = App::new();
        bare.set_data_root(t.0.join(format!("bare-{}", size[0])));
        bare.open_page("game-content").unwrap();
        bare.dispatch(Action::GameSetup(SetupAction::ContentOrigin(Some(Origin::Package))));
        written.push(shot(&mut h, &mut bare, "content-empty", "game-content", None));

        // The Presets lens over the package's Team Rush.
        let id = app.game_content_rows().into_iter().find(|r| r.title == "Team Rush").expect("Team Rush is listed").id;
        app.game_content_open(&id, crate::app::game_setup::game_content::RowAction::Open, Some(Lens::Presets), true).unwrap();
        app.preset_apply(PresetEdit::Select("Long rush".into())).unwrap();
        written.push(shot(&mut h, &mut app, "presets", "screen-game-type", None));
        // Only the five values Long rush sets.
        only_what_it_changes(&mut h, &mut app);
        written.push(shot(&mut h, &mut app, "presets-changed", "screen-game-type", None));
        only_what_it_changes(&mut h, &mut app);
        // The starting weapon's menu, open: the names the script writes.
        // The form scrolls down to it first.
        h.frames(&mut app, 2).unwrap();
        let form = h.scene.items.iter().find(|i| i.window.contains("##presets-form")).expect("the form is drawn").rect;
        h.mouse([(form[0] + form[2]) * 0.5, (form[1] + form[3]) * 0.5], false);
        h.step(&mut app, &Step::Wheel(-30.0)).unwrap();
        // The vehicle and weapon menus, each showing its value by name.
        written.push(shot(&mut h, &mut app, "presets-vehicles", "screen-game-type", None));
        h.frames(&mut app, 2).unwrap();
        let weapon = h.scene.items.iter().find(|i| i.label.ends_with("###preset-set-89")).expect("the starting weapon is drawn").rect;
        let at = [(weapon[0] + weapon[2]) * 0.5, (weapon[1] + weapon[3]) * 0.5];
        h.mouse(at, true);
        h.frames(&mut app, 1).unwrap();
        h.mouse(at, false);
        h.frames(&mut app, 2).unwrap();
        written.push(shot(&mut h, &mut app, "presets-menu", "screen-game-type", None));
        // Escape closes the picker with nothing picked.
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert!(item_at(&h, "preset-set-89-find").is_none(), "Escape closes the list");
        h.mouse([(form[0] + form[2]) * 0.5, (form[1] + form[3]) * 0.5], false);
        h.step(&mut app, &Step::Wheel(30.0)).unwrap();
        h.mouse([-1.0e4, -1.0e4], false);
        // The same game type on its Rules and Map setup lenses.
        app.game_type_lens(Lens::Rules);
        written.push(shot(&mut h, &mut app, "rules-head", "screen-game-type", None));
        app.game_type_lens(Lens::MapSetup);
        written.push(shot(&mut h, &mut app, "map-setup-head", "screen-game-type", None));
        app.game_type_lens(Lens::Presets);
        // A preset name at the 31-character cap in the list and over the form.
        app.preset_apply(PresetEdit::Rename("Twenty-minute rush, magnum only".into())).unwrap();
        written.push(shot(&mut h, &mut app, "presets-long-name", "screen-game-type", None));
        // The long-named game type has no presets.
        let id = app.game_content_rows().into_iter().find(|r| r.title == LONG).expect("the long name is listed").id;
        app.game_content_open(&id, crate::app::game_setup::game_content::RowAction::Open, Some(Lens::Presets), true).unwrap();
        written.push(shot(&mut h, &mut app, "presets-empty", "screen-game-type", None));
        // The broken one says why and offers the Rules lens.
        let id = app.game_content_rows().into_iter().find(|r| r.title == "Broken rush").expect("the broken one is listed").id;
        app.game_content_open(&id, crate::app::game_setup::game_content::RowAction::Open, Some(Lens::Presets), true).unwrap();
        written.push(shot(&mut h, &mut app, "presets-error", "screen-game-type", None));
        // Slayer, built in, with a preset of its own.
        app.game_type_open("Slayer (built in)", None, Lens::Presets, true).unwrap();
        let text = format!("{}\npreset \"Pro\" {{\n    about \"Fifty kills.\"\n    score_limit = 50\n}}\n", app.rules.text.trim_end());
        app.rules.set_text(text);
        written.push(shot(&mut h, &mut app, "presets-slayer", "screen-game-type", None));
        // Firefight's Map setup, the lens only a map mode is offered, with
        // no level open.
        app.game_content_open("firefight", crate::app::game_setup::game_content::RowAction::MapSetup, None, true).unwrap();
        written.push(shot(&mut h, &mut app, "map-setup-firefight", "screen-game-type", None));

        // Skulls and Campaigns: each fresh, then in use.
        for page in ["skulls", "campaigns"] {
            let mut fresh = App::new();
            fresh.set_data_root(t.0.join(format!("{page}-fresh-{}", size[0])));
            fresh.open_page(page).unwrap();
            written.push(shot(&mut h, &mut fresh, &format!("{page}-fresh"), page, None));
            let mut used = App::new();
            used.set_data_root(t.0.join(format!("{page}-used-{}", size[0])));
            if page == "campaigns" {
                used.dispatch(Action::GameSetup(SetupAction::Skulls(SkullsEdit::Switch { index: 11, on: true })));
                let package = used.save_package(None).unwrap();
                used.skulls_save(&package).unwrap();
            }
            super::gate::game_setup_page(&mut used, page);
            written.push(shot(&mut h, &mut used, page, page, None));
            // Add mission's picker, open over the page.
            if page == "campaigns" {
                h.frames(&mut used, 2).unwrap();
                let add = item_at(&h, "campaign-add").expect("Add mission is drawn");
                let at = [(add[0] + add[2]) * 0.5, (add[1] + add[3]) * 0.5];
                h.mouse(at, true);
                h.frames(&mut used, 1).unwrap();
                h.mouse(at, false);
                h.frames(&mut used, 2).unwrap();
                written.push(shot(&mut h, &mut used, "campaigns-add", page, None));
                h.mouse([-1.0e4, -1.0e4], false);
                h.step(&mut used, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
                // The selected mission's saved-set picker, open.
                h.step(&mut used, &Step::Click("pane-campaigns-about>###mission-skulls".into(), crate::script::Button::Left)).unwrap();
                assert!(h.scene.find("###menu-mission-set-0").is_ok());
                written.push(shot(&mut h, &mut used, "campaigns-skulls", page, None));
                h.step(&mut used, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
            }
        }
    }
    for path in &written {
        eprintln!("shot: {}", path.display());
    }
    drop(turn);
}
